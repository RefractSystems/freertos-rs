//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M33 + ST7735S 80x160 IPS SPI0 LCD demo
//! for the `GigaDevice GD-xD-W515-EVAL 2023-05 V1.0` board.
//!
//! LCD header silkscreen (`BLK | NSS | MISO | RES | MOSI | SCK | 3V3 | GND`):
//! - `SPI0_NSS`:  `PA4` (GPIO output)
//! - `SPI0_SCK`:  `PA5` (AF5)
//! - `LCD_DC`:    `PA6` (`MISO` pin on header, GPIO output)
//! - `SPI0_MOSI`: `PA7` (AF5)
//! - `LCD_RES`:   `PB1` (GPIO output)
//! - `LED3`:      `PB0` (GPIO output)

#![no_std]

use core::ffi::c_void;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};

use freertos_rs::ffi::{vTaskDelay, vTaskStartScheduler, xTaskCreate};
use freertos_rs::types::UBaseType;

/* GD32W515 peripheral bases (SVD-derived). */
const RCU_BASE: u32 = 0x4002_3800;
const RCU_AHB1EN: u32 = RCU_BASE + 0x30;
const RCU_APB2EN: u32 = RCU_BASE + 0x44;

const GPIOA_BASE: u32 = 0x4002_0000;
const GPIOA_CTL: u32 = GPIOA_BASE + 0x00;
const GPIOA_OSPD: u32 = GPIOA_BASE + 0x08;
const GPIOA_BOP: u32 = GPIOA_BASE + 0x18;
const GPIOA_AFSEL0: u32 = GPIOA_BASE + 0x20;
const GPIOA_BC: u32 = GPIOA_BASE + 0x28;

const GPIOB_BASE: u32 = 0x4002_0400;
const GPIOB_CTL: u32 = GPIOB_BASE + 0x00;
const GPIOB_BOP: u32 = GPIOB_BASE + 0x18;
const GPIOB_BC: u32 = GPIOB_BASE + 0x28;

const SPI0_BASE: u32 = 0x4001_3000;
const SPI0_CTL0: u32 = SPI0_BASE + 0x00;
const SPI0_CTL1: u32 = SPI0_BASE + 0x04;
const SPI0_STAT: u32 = SPI0_BASE + 0x08;
const SPI0_DATA: u32 = SPI0_BASE + 0x0C;

const PIN_NSS: u32 = 1 << 4; /* PA4 */
const PIN_DC: u32 = 1 << 6; /* PA6 (labeled MISO on LCD header) */
const PIN_LED3: u32 = 1 << 0; /* PB0 */
const PIN_RES: u32 = 1 << 1; /* PB1 */

const GD32W515_IRC16M_HZ: u32 = 16_000_000;
const GD32W515_TICK_HZ: u32 = 1000;

/* 0.96" 80x160 IPS ST7735S in landscape (160x80), typical panel offsets (1, 26). */
const LCD_W: u16 = 160;
const LCD_H: u16 = 80;
const X_OFF: u16 = 1;
const Y_OFF: u16 = 26;

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid GD32W515 MMIO register addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid GD32W515 MMIO register addresses.
    unsafe { read_volatile(addr as *const u32) }
}

fn delay_ms(ms: u32) {
    // SAFETY: Called from a running FreeRTOS task.
    unsafe { vTaskDelay(ms) };
}

fn spi0_xfer(byte: u8) -> u8 {
    while (mmio_read(SPI0_STAT) & (1 << 1)) == 0 {} /* TBE */
    mmio_write(SPI0_DATA, byte as u32);
    while (mmio_read(SPI0_STAT) & (1 << 0)) == 0 {} /* RBNE */
    mmio_read(SPI0_DATA) as u8
}

fn lcd_cmd(cmd: u8) {
    mmio_write(GPIOA_BC, PIN_DC);
    let _ = spi0_xfer(cmd);
}

fn lcd_data(data: u8) {
    mmio_write(GPIOA_BOP, PIN_DC);
    let _ = spi0_xfer(data);
}

fn lcd_data_slice(data: &[u8]) {
    mmio_write(GPIOA_BOP, PIN_DC);
    for &b in data {
        let _ = spi0_xfer(b);
    }
}

fn lcd_data_u16(color: u16) {
    mmio_write(GPIOA_BOP, PIN_DC);
    let _ = spi0_xfer((color >> 8) as u8);
    let _ = spi0_xfer(color as u8);
}

fn lcd_set_window(x0: u16, y0: u16, x1: u16, y1: u16) {
    let xs = x0 + X_OFF;
    let xe = x1 + X_OFF;
    let ys = y0 + Y_OFF;
    let ye = y1 + Y_OFF;
    lcd_cmd(0x2A);
    lcd_data_slice(&[(xs >> 8) as u8, xs as u8, (xe >> 8) as u8, xe as u8]);
    lcd_cmd(0x2B);
    lcd_data_slice(&[(ys >> 8) as u8, ys as u8, (ye >> 8) as u8, ye as u8]);
    lcd_cmd(0x2C);
}

fn lcd_fill_rect(x: u16, y: u16, w: u16, h: u16, color: u16) {
    if w == 0 || h == 0 {
        return;
    }
    mmio_write(GPIOA_BC, PIN_NSS);
    lcd_set_window(x, y, x + w - 1, y + h - 1);
    mmio_write(GPIOA_BOP, PIN_DC);
    let hi = (color >> 8) as u8;
    let lo = color as u8;
    let total = (w as u32) * (h as u32);
    for _ in 0..total {
        let _ = spi0_xfer(hi);
        let _ = spi0_xfer(lo);
    }
    mmio_write(GPIOA_BOP, PIN_NSS);
}

fn st7735s_init() {
    mmio_write(GPIOA_BC, PIN_NSS);

    /* Hardware reset pulse */
    mmio_write(GPIOB_BC, PIN_RES);
    delay_ms(50);
    mmio_write(GPIOB_BOP, PIN_RES);
    delay_ms(120);

    lcd_cmd(0x11); /* Sleep Out */
    delay_ms(120);

    lcd_cmd(0x21); /* Display Inversion On (0.96" IPS panels) */
    lcd_cmd(0xB1);
    lcd_data_slice(&[0x05, 0x3A, 0x3A]);
    lcd_cmd(0xB2);
    lcd_data_slice(&[0x05, 0x3A, 0x3A]);
    lcd_cmd(0xB3);
    lcd_data_slice(&[0x05, 0x3A, 0x3A, 0x05, 0x3A, 0x3A]);
    lcd_cmd(0xB4);
    lcd_data(0x03);
    lcd_cmd(0xC0);
    lcd_data_slice(&[0x62, 0x02, 0x04]);
    lcd_cmd(0xC1);
    lcd_data(0xC0);
    lcd_cmd(0xC2);
    lcd_data_slice(&[0x0D, 0x00]);
    lcd_cmd(0xC3);
    lcd_data_slice(&[0x8D, 0x6A]);
    lcd_cmd(0xC4);
    lcd_data_slice(&[0x8D, 0xEE]);
    lcd_cmd(0xC5);
    lcd_data(0x0E);
    lcd_cmd(0x36); /* MADCTL: landscape 160x80, BGR */
    lcd_data(0x78);
    lcd_cmd(0x3A); /* COLMOD: 16-bit RGB565 */
    lcd_data(0x05);
    lcd_cmd(0x29); /* Display On */
    delay_ms(20);

    mmio_write(GPIOA_BOP, PIN_NSS);
}

fn glyph_5x7(ch: u8) -> [u8; 5] {
    match ch {
        b'V' => [0x1F, 0x20, 0x40, 0x20, 0x1F],
        b'i' => [0x00, 0x44, 0x7D, 0x40, 0x00],
        b'r' => [0x7C, 0x08, 0x04, 0x04, 0x08],
        b't' => [0x04, 0x3F, 0x44, 0x40, 0x20],
        b'M' => [0x7F, 0x02, 0x0C, 0x02, 0x7F],
        b'C' => [0x3E, 0x41, 0x41, 0x41, 0x22],
        b'U' => [0x3F, 0x40, 0x40, 0x40, 0x3F],
        b'f' => [0x08, 0x7E, 0x09, 0x01, 0x02],
        b'e' => [0x38, 0x54, 0x54, 0x54, 0x18],
        b'o' => [0x38, 0x44, 0x44, 0x44, 0x38],
        b's' => [0x48, 0x54, 0x54, 0x54, 0x20],
        b'-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        _ => [0x00, 0x00, 0x00, 0x00, 0x00],
    }
}

fn draw_text(x: u16, y: u16, text: &[u8], scale: u16, fg: u16, bg: u16) {
    for (idx, &ch) in text.iter().enumerate() {
        let gx = x + (idx as u16) * 6 * scale;
        let cols = glyph_5x7(ch);
        mmio_write(GPIOA_BC, PIN_NSS);
        lcd_set_window(gx, y, gx + 5 * scale - 1, y + 7 * scale - 1);
        for row in 0..7u16 {
            for _sy in 0..scale {
                for col in 0..5usize {
                    let on = (cols[col] & (1 << row)) != 0;
                    let c = if on { fg } else { bg };
                    for _sx in 0..scale {
                        lcd_data_u16(c);
                    }
                }
            }
        }
        mmio_write(GPIOA_BOP, PIN_NSS);
    }
}

extern "C" fn lcd_task(_arg: *mut c_void) {
    st7735s_init();

    let bg: u16 = 0x0843; /* Dark navy */
    let accent: u16 = 0x07E0; /* Green */
    let cyan: u16 = 0x07FF;
    let white: u16 = 0xFFFF;

    lcd_fill_rect(0, 0, LCD_W, LCD_H, bg);
    lcd_fill_rect(0, 0, LCD_W, 4, accent);
    lcd_fill_rect(0, LCD_H - 4, LCD_W, 4, accent);

    /* "VirtMCU" at scale 3: 7 chars * 6 * 3 = 126 px -> x = 17 */
    draw_text(17, 16, b"VirtMCU", 3, cyan, bg);
    /* "freertos-rs" at scale 2: 11 chars * 6 * 2 = 132 px -> x = 14 */
    draw_text(14, 48, b"freertos-rs", 2, white, bg);

    let mut pulse = false;
    loop {
        pulse = !pulse;
        lcd_fill_rect(72, 68, 16, 4, if pulse { accent } else { 0x2104 });
        delay_ms(500);
    }
}

extern "C" fn led_task(_arg: *mut c_void) {
    let mut on = false;
    loop {
        on = !on;
        if on {
            mmio_write(GPIOB_BOP, PIN_LED3);
        } else {
            mmio_write(GPIOB_BC, PIN_LED3);
        }
        delay_ms(250);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    /* Keep SRAM0..3 clocks enabled; enable GPIOA (bit 0) + GPIOB (bit 1). */
    let ahb1en = mmio_read(RCU_AHB1EN);
    mmio_write(RCU_AHB1EN, ahb1en | 0x000F_0003);

    /* Enable SPI0 clock (bit 12 in RCU_APB2EN). */
    let apb2en = mmio_read(RCU_APB2EN);
    mmio_write(RCU_APB2EN, apb2en | (1 << 12));

    /* GPIOA: PA4 (NSS) & PA6 (DC) output; PA5 (SCK) & PA7 (MOSI) AF5 high-speed. */
    let mut pa_ctl = mmio_read(GPIOA_CTL);
    pa_ctl &= !((0b11 << 8) | (0b11 << 10) | (0b11 << 12) | (0b11 << 14));
    pa_ctl |= (0b01 << 8) | (0b10 << 10) | (0b01 << 12) | (0b10 << 14);
    mmio_write(GPIOA_CTL, pa_ctl);

    let mut pa_ospd = mmio_read(GPIOA_OSPD);
    pa_ospd |= (0b11 << 8) | (0b11 << 10) | (0b11 << 12) | (0b11 << 14);
    mmio_write(GPIOA_OSPD, pa_ospd);

    let mut pa_af0 = mmio_read(GPIOA_AFSEL0);
    pa_af0 &= !((0xF << 20) | (0xF << 28));
    pa_af0 |= (5 << 20) | (5 << 28);
    mmio_write(GPIOA_AFSEL0, pa_af0);

    /* GPIOB: PB0 (LED3) & PB1 (RES) output. */
    let mut pb_ctl = mmio_read(GPIOB_CTL);
    pb_ctl &= !((0b11 << 0) | (0b11 << 2));
    pb_ctl |= (0b01 << 0) | (0b01 << 2);
    mmio_write(GPIOB_CTL, pb_ctl);

    mmio_write(GPIOA_BOP, PIN_NSS | PIN_DC);
    mmio_write(GPIOB_BOP, PIN_RES);

    /* SPI0: master, 8-bit, Mode 0 (CKPL=0, CKPH=0), SWNSSEN=1, SWNSS=1, PSC=2, SPIEN=1. */
    mmio_write(SPI0_CTL1, 0);
    mmio_write(SPI0_CTL0, 0x0344);

    // SAFETY: Configures SysTick reload for 16 MHz IRC16M before scheduler start.
    unsafe { vPortConfigureSysTick(GD32W515_IRC16M_HZ, GD32W515_TICK_HZ) };

    // SAFETY: Task entry points and static names live for the duration of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(lcd_task),
            c"lcd".as_ptr(),
            512,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(led_task),
            c"led".as_ptr(),
            256,
            core::ptr::null_mut(),
            1 as UBaseType,
            core::ptr::null_mut(),
        );
        vTaskStartScheduler();
    }

    loop {}
}

unsafe extern "C" {
    static __stack_top: u32;
    static __data_load: u32;
    static mut __data_start: u32;
    static mut __data_end: u32;
    static mut __bss_start: u32;
    static mut __bss_end: u32;

    fn vPortConfigureSysTick(cpu_hz: u32, tick_hz: u32);
    fn SVC_Handler();
    fn PendSV_Handler();
    fn SysTick_Handler();
}

extern "C" fn default_handler() {
    loop {}
}

#[unsafe(no_mangle)]
pub extern "C" fn Reset_Handler() {
    // SAFETY: Linker symbols define valid flash/SRAM `.data` and `.bss` ranges.
    unsafe {
        let mut src = addr_of!(__data_load);
        let mut dst = addr_of_mut!(__data_start);
        let data_end = addr_of_mut!(__data_end);
        while dst < data_end {
            write_volatile(dst, read_volatile(src));
            src = src.add(1);
            dst = dst.add(1);
        }

        let mut bss = addr_of_mut!(__bss_start);
        let bss_end = addr_of_mut!(__bss_end);
        while bss < bss_end {
            write_volatile(bss, 0);
            bss = bss.add(1);
        }
    }

    main();
    loop {}
}

#[repr(C)]
pub struct VectorTable {
    sp: *const u32,
    vectors: [Option<unsafe extern "C" fn()>; 63],
}

// SAFETY: Vector table holds only immutable function pointers and linker-provided stack top.
unsafe impl Sync for VectorTable {}

#[unsafe(link_section = ".vectors")]
#[unsafe(no_mangle)]
pub static VECTORS: VectorTable = VectorTable {
    sp: addr_of!(__stack_top),
    vectors: {
        let mut table: [Option<unsafe extern "C" fn()>; 63] = [None; 63];
        table[0] = Some(Reset_Handler);
        table[1] = Some(default_handler);
        table[2] = Some(default_handler);
        table[3] = Some(default_handler);
        table[4] = Some(default_handler);
        table[5] = Some(default_handler);
        table[10] = Some(SVC_Handler);
        table[13] = Some(PendSV_Handler);
        table[14] = Some(SysTick_Handler);
        table
    },
};
