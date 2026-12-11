//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M33 + Sharp LS013B7DH03 128x128 SPI Memory LCD
//! demo for physical Silicon Labs `BRD4001A` WSTK + `BRD4180A` (`EFR32MG21A020F1024`).

#![no_std]

use core::ffi::c_void;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};

use freertos_rs::ffi::{vTaskDelay, vTaskStartScheduler, xTaskCreate};
use freertos_rs::types::UBaseType;

/* EFR32MG21 peripheral bases (NS @ 0x5000_0000, accessible from Secure state). */
const GPIO_BASE: u32 = 0x5003_C000;
const GPIO_PORTA_MODEL: u32 = GPIO_BASE + 0x004;
const GPIO_PORTA_DOUT: u32 = GPIO_BASE + 0x010;
const GPIO_PORTC_MODEL: u32 = GPIO_BASE + 0x064;
const GPIO_PORTC_DOUT: u32 = GPIO_BASE + 0x070;
const GPIO_PORTD_MODEL: u32 = GPIO_BASE + 0x094;
const GPIO_PORTD_DOUT: u32 = GPIO_BASE + 0x0A0;
const GPIO_USART0_ROUTEEN: u32 = GPIO_BASE + 0x5AC;
const GPIO_USART0_CLKROUTE: u32 = GPIO_BASE + 0x5C0;
const GPIO_USART0_TXROUTE: u32 = GPIO_BASE + 0x5C4;

const USART0_BASE: u32 = 0x5005_8000;
const USART0_EN: u32 = USART0_BASE + 0x004;
const USART0_CTRL: u32 = USART0_BASE + 0x008;
const USART0_CMD: u32 = USART0_BASE + 0x014;
const USART0_STATUS: u32 = USART0_BASE + 0x018;
const USART0_CLKDIV: u32 = USART0_BASE + 0x01C;
const USART0_TXDATA: u32 = USART0_BASE + 0x03C;

const USART_EN_EN: u32 = 1 << 0;
const USART_CTRL_SYNC: u32 = 1 << 0;
const USART_CMD_RXEN: u32 = 1 << 0;
const USART_CMD_TXEN: u32 = 1 << 2;
const USART_CMD_MASTEREN: u32 = 1 << 4;
const USART_STATUS_TXC: u32 = 1 << 5;
const USART_STATUS_TXBL: u32 = 1 << 6;

const PIN_PA00: u32 = 1 << 0;
const PIN_SCS: u32 = 1 << 3; /* PC03 (active high) */
const PIN_PD04: u32 = 1 << 4; /* PD04 (DISP_ENABLE on BRD4180A) */

const LS0XX_CMD_WRITE: u8 = 0x01;
const LS0XX_CMD_VCOM: u8 = 0x02;
const LS0XX_CMD_CLEAR: u8 = 0x04;
const LCD_WIDTH_BYTES: usize = 16; /* 128 px / 8 */
const LCD_HEIGHT: usize = 128;

/* Default boot clock is HFRCODPLL ~19 MHz. */
const EFR32MG21_CPU_HZ: u32 = 19_000_000;
const EFR32MG21_TICK_HZ: u32 = 1000;

/* 5x7 font glyphs (column-major, LSB = top row) for "FRustOS". */
const BANNER_GLYPHS: [[u8; 5]; 7] = [
    [0x7F, 0x09, 0x09, 0x09, 0x01], /* F */
    [0x7F, 0x09, 0x19, 0x29, 0x46], /* R */
    [0x3C, 0x40, 0x40, 0x20, 0x7C], /* u */
    [0x48, 0x54, 0x54, 0x54, 0x20], /* s */
    [0x04, 0x3F, 0x44, 0x40, 0x20], /* t */
    [0x3E, 0x41, 0x41, 0x41, 0x3E], /* O */
    [0x26, 0x49, 0x49, 0x49, 0x32], /* S */
];

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid EFR32MG21 MMIO register addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid EFR32MG21 MMIO register addresses.
    unsafe { read_volatile(addr as *const u32) }
}

fn spi_tx(byte: u8) {
    while (mmio_read(USART0_STATUS) & USART_STATUS_TXBL) == 0 {}
    mmio_write(USART0_TXDATA, byte as u32);
    while (mmio_read(USART0_STATUS) & USART_STATUS_TXC) == 0 {}
}

fn lcd_clear(vcom: u8) {
    mmio_write(GPIO_PORTC_DOUT, PIN_SCS);
    spi_tx(LS0XX_CMD_CLEAR | vcom);
    spi_tx(0x00);
    mmio_write(GPIO_PORTC_DOUT, 0);
}

fn lcd_render_banner(vcom: u8) {
    /* Clear screen to white (0xFF) first, then draw black (0) "FRustOS" banner. */
    mmio_write(GPIO_PORTC_DOUT, PIN_SCS);
    spi_tx(LS0XX_CMD_WRITE | vcom);

    for row in 0..LCD_HEIGHT {
        let mut line = [0xFFu8; LCD_WIDTH_BYTES];
        if (52..66).contains(&row) {
            let glyph_row = (row - 52) / 2; /* 2x vertical scale */
            for (ch_idx, glyph) in BANNER_GLYPHS.iter().enumerate() {
                for (col_idx, &col_bits) in glyph.iter().enumerate() {
                    if (col_bits & (1 << glyph_row)) != 0 {
                        let x0 = 22 + ch_idx * 12 + col_idx * 2;
                        for dx in 0..2 {
                            let x = x0 + dx;
                            line[x >> 3] &= !(1u8 << (x & 7));
                        }
                    }
                }
            }
        }
        spi_tx((row + 1) as u8);
        for &b in &line {
            spi_tx(b);
        }
        spi_tx(0x00);
    }

    spi_tx(0x00);
    mmio_write(GPIO_PORTC_DOUT, 0);
}

extern "C" fn lcd_task(_arg: *mut c_void) {
    /* Wait briefly for WSTK board controller to release display, then clear & draw. */
    // SAFETY: Called from running FreeRTOS task.
    unsafe { vTaskDelay(50) };
    lcd_clear(0);
    // SAFETY: Called from running FreeRTOS task.
    unsafe { vTaskDelay(10) };
    lcd_render_banner(0);

    let mut vcom = 0u8;
    loop {
        // SAFETY: Called from running FreeRTOS task.
        unsafe { vTaskDelay(500) };
        vcom ^= LS0XX_CMD_VCOM;
        /* Toggle VCOM via minimal 0-line VCOM update (or re-render). */
        mmio_write(GPIO_PORTC_DOUT, PIN_SCS);
        spi_tx(vcom);
        spi_tx(0x00);
        mmio_write(GPIO_PORTC_DOUT, 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    /* Configure PA00, PC00 (MOSI), PC02 (CLK), PC03 (SCS), PD04 (DISP_ENABLE) as push-pull outputs. */
    mmio_write(GPIO_PORTA_MODEL, 4 << 0);
    mmio_write(
        GPIO_PORTC_MODEL,
        (4 << 0) | (4 << 8) | (4 << 12),
    );
    mmio_write(GPIO_PORTD_MODEL, 4 << 16);

    mmio_write(GPIO_PORTC_DOUT, 0);
    mmio_write(GPIO_PORTA_DOUT, PIN_PA00);
    mmio_write(GPIO_PORTD_DOUT, PIN_PD04);

    /* Route USART0 TX -> PC00, CLK -> PC02. */
    mmio_write(GPIO_USART0_CLKROUTE, (2 << 0) | (2 << 16));
    mmio_write(GPIO_USART0_TXROUTE, (2 << 0) | (0 << 16));
    mmio_write(GPIO_USART0_ROUTEEN, (1 << 3) | (1 << 4)); /* CLKPEN | TXPEN */

    /* Configure USART0 as synchronous SPI master (LSB-first, CTRL.MSBF = 0), < 1.1 MHz SCLK. */
    mmio_write(USART0_EN, USART_EN_EN);
    mmio_write(USART0_CTRL, USART_CTRL_SYNC);
    mmio_write(USART0_CLKDIV, 0x1000);
    mmio_write(
        USART0_CMD,
        USART_CMD_RXEN | USART_CMD_TXEN | USART_CMD_MASTEREN,
    );

    // SAFETY: Configures SysTick reload for ~19 MHz HFRCODPLL before scheduler start.
    unsafe { vPortConfigureSysTick(EFR32MG21_CPU_HZ, EFR32MG21_TICK_HZ) };

    // SAFETY: Task entry point and static name live for the duration of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(lcd_task),
            c"lcd".as_ptr(),
            512,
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
