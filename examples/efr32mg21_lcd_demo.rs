//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M33 + Sharp LS013B7DH03 128x128 SPI Memory LCD
//! demo for `silabs/efr32mg21` (EFR32xG21/MG21 WSTK + BRD4001A, `T-17208`).
//!
//! Renders a 128x128 1bpp `"VirtMCU"` banner over `USART0` synchronous SPI (`CTRL.SYNC=1`,
//! LSB-first `CTRL.MSBF=0`) with GPIO control lines `PA00` (`DISP`), `PC03` (`SCS`, active high),
//! and `PD04` (`EXTCOMIN`), while logging `SysTick`/`PendSV` task switches on `USART1` UART.

#![no_std]

use core::ffi::c_void;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    queue_receive_blocking, queue_send_blocking, vTaskDelay, vTaskEnterCritical, vTaskExitCritical,
    vTaskStartScheduler, with_kernel, xTaskCreate,
};
use freertos_rs::kernel::GenHandle;
use freertos_rs::types::{UBaseType, PORT_MAX_DELAY};

/* EFR32MG21 peripheral bases (SVD-derived). */
const CMU_BASE: u32 = 0x5000_8000;
const CMU_SYSCLKCTRL: u32 = CMU_BASE + 0x070;

const GPIO_BASE: u32 = 0x5003_C000;
const GPIO_PORTA_MODEL: u32 = GPIO_BASE + 0x004;
const GPIO_PORTA_DOUT: u32 = GPIO_BASE + 0x010;
const GPIO_PORTC_MODEL: u32 = GPIO_BASE + 0x064;
const GPIO_PORTC_DOUT: u32 = GPIO_BASE + 0x070;
const GPIO_PORTD_MODEL: u32 = GPIO_BASE + 0x094;
const GPIO_PORTD_DOUT: u32 = GPIO_BASE + 0x0A0;

const USART0_BASE: u32 = 0x5005_8000;
const USART0_EN: u32 = USART0_BASE + 0x004;
const USART0_CTRL: u32 = USART0_BASE + 0x008;
const USART0_CMD: u32 = USART0_BASE + 0x014;
const USART0_STATUS: u32 = USART0_BASE + 0x018;
const USART0_TXDATA: u32 = USART0_BASE + 0x03C;

const USART1_BASE: u32 = 0x5005_C000;
const USART1_EN: u32 = USART1_BASE + 0x004;
const USART1_CMD: u32 = USART1_BASE + 0x014;
const USART1_TXDATA: u32 = USART1_BASE + 0x03C;

const USART_EN_EN: u32 = 1 << 0;
const USART_CTRL_SYNC: u32 = 1 << 0;
const USART_CMD_RXEN: u32 = 1 << 0;
const USART_CMD_TXEN: u32 = 1 << 2;
const USART_CMD_MASTEREN: u32 = 1 << 4;
const USART_STATUS_TXC: u32 = 1 << 5;
const USART_STATUS_TXBL: u32 = 1 << 6;

/* WSTK BRD4001A Memory LCD control pins. */
const PIN_DISP: u32 = 1 << 0; /* PA00 */
const PIN_SCS: u32 = 1 << 3; /* PC03 */
const PIN_EXTCOMIN: u32 = 1 << 4; /* PD04 */

/* Sharp LS013B7DH03 commands (assets/parts/sharp/vendor/ls0xx.c). */
const LS0XX_CMD_WRITE: u8 = 0x01;
const LS0XX_CMD_CLEAR: u8 = 0x04;
const LCD_WIDTH_BYTES: usize = 16; /* 128 px / 8 */
const LCD_HEIGHT: usize = 128;

const EFR32MG21_CPU_HZ: u32 = 64_000_000;
const EFR32MG21_TICK_HZ: u32 = 1000;

static SPI_MTX_RAW: AtomicU32 = AtomicU32::new(0);
static ROUND_SEM_RAW: AtomicU32 = AtomicU32::new(0);

/* 5x7 font glyphs (column-major, LSB = top row) for "VirtMCU". */
const GLYPH_V_UPPER: [u8; 5] = [0x1F, 0x20, 0x40, 0x20, 0x1F];
const GLYPH_I_LOWER: [u8; 5] = [0x00, 0x44, 0x7D, 0x40, 0x00];
const GLYPH_R_LOWER: [u8; 5] = [0x7C, 0x08, 0x04, 0x04, 0x08];
const GLYPH_T_LOWER: [u8; 5] = [0x04, 0x3F, 0x44, 0x40, 0x20];
const GLYPH_M_UPPER: [u8; 5] = [0x7F, 0x02, 0x0C, 0x02, 0x7F];
const GLYPH_C_UPPER: [u8; 5] = [0x3E, 0x41, 0x41, 0x41, 0x22];
const GLYPH_U_UPPER: [u8; 5] = [0x3F, 0x40, 0x40, 0x40, 0x3F];

const BANNER_GLYPHS: [[u8; 5]; 7] = [
    GLYPH_V_UPPER,
    GLYPH_I_LOWER,
    GLYPH_R_LOWER,
    GLYPH_T_LOWER,
    GLYPH_M_UPPER,
    GLYPH_C_UPPER,
    GLYPH_U_UPPER,
];

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid EFR32MG21 SVD-derived MMIO register addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid EFR32MG21 SVD-derived MMIO register addresses.
    unsafe { read_volatile(addr as *const u32) }
}

fn uart_putc(c: u8) {
    mmio_write(USART1_TXDATA, c as u32);
}

fn uart_puts(s: &[u8]) {
    for &b in s {
        uart_putc(b);
    }
}

fn spi_tx(byte: u8) {
    while (mmio_read(USART0_STATUS) & USART_STATUS_TXBL) == 0 {}
    mmio_write(USART0_TXDATA, byte as u32);
    while (mmio_read(USART0_STATUS) & USART_STATUS_TXC) == 0 {}
}

fn lcd_clear_screen() {
    mmio_write(GPIO_PORTC_DOUT, PIN_SCS);
    spi_tx(LS0XX_CMD_CLEAR);
    spi_tx(0x00);
    mmio_write(GPIO_PORTC_DOUT, 0);
}

/// Computes the 16-byte LSB-first row for a `"VirtMCU"` banner centered at 2x scale
/// inside a 1px black border on white background (1 = white, 0 = black).
fn build_banner_row(y: usize) -> [u8; LCD_WIDTH_BYTES] {
    let mut row = [0xFFu8; LCD_WIDTH_BYTES];
    /* Top and bottom 2px border. */
    if y < 2 || y >= LCD_HEIGHT - 2 {
        return [0x00u8; LCD_WIDTH_BYTES];
    }
    /* Left and right 2px border. */
    row[0] &= !0x03;
    row[LCD_WIDTH_BYTES - 1] &= !0xC0;

    /* Center 7 chars * (5*2 + 2) - 2 = 82 px wide at x0 = 23, y0 = 57 (14 px tall). */
    const X0: usize = 23;
    const Y0: usize = 57;
    if y >= Y0 && y < Y0 + 14 {
        let gy = (y - Y0) / 2;
        for (ci, glyph) in BANNER_GLYPHS.iter().enumerate() {
            let cx = X0 + ci * 12;
            for (col_idx, &col_bits) in glyph.iter().enumerate() {
                if ((col_bits >> gy) & 1) != 0 {
                    for dx in 0..2 {
                        let px = cx + col_idx * 2 + dx;
                        row[px / 8] &= !(1u8 << (px % 8));
                    }
                }
            }
        }
    }
    row
}

fn lcd_write_row(line_1based: u8, row: &[u8; LCD_WIDTH_BYTES]) {
    mmio_write(GPIO_PORTC_DOUT, PIN_SCS);
    spi_tx(LS0XX_CMD_WRITE);
    spi_tx(line_1based);
    for &b in row {
        spi_tx(b);
    }
    spi_tx(0x00);
    spi_tx(0x00);
    mmio_write(GPIO_PORTC_DOUT, 0);
}

extern "C" fn task_a(_arg: *mut c_void) {
    let mtx = GenHandle::from_raw_u32(SPI_MTX_RAW.load(Ordering::Acquire)).expect("mtx handle");
    let sem = GenHandle::from_raw_u32(ROUND_SEM_RAW.load(Ordering::Acquire)).expect("sem handle");

    for round in 0..2u8 {
        let _ = queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY);
        if round == 0 {
            lcd_clear_screen();
            for y in 0..LCD_HEIGHT {
                let row = build_banner_row(y);
                lcd_write_row((y + 1) as u8, &row);
            }
        } else {
            /* Underline accent beneath "VirtMCU" on round 1. */
            let mut accent = [0xFFu8; LCD_WIDTH_BYTES];
            accent[0] &= !0x03;
            accent[LCD_WIDTH_BYTES - 1] &= !0xC0;
            for x in 23..105 {
                accent[x / 8] &= !(1u8 << (x % 8));
            }
            lcd_write_row(75, &accent);
            lcd_write_row(76, &accent);
        }

        // SAFETY: Critical section around UART log line from task context.
        unsafe { vTaskEnterCritical() };
        uart_puts(b"TASK_A ROUND=");
        uart_putc(b'0' + round);
        uart_putc(b'\n');
        // SAFETY: Matches vTaskEnterCritical above.
        unsafe { vTaskExitCritical() };

        let _ = queue_send_blocking(mtx, &[], 0, false);
        let _ = queue_send_blocking(sem, &[], 0, false);
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(2) };
    }

    loop {
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

extern "C" fn task_b(_arg: *mut c_void) {
    let mtx = GenHandle::from_raw_u32(SPI_MTX_RAW.load(Ordering::Acquire)).expect("mtx handle");
    let sem = GenHandle::from_raw_u32(ROUND_SEM_RAW.load(Ordering::Acquire)).expect("sem handle");

    for round in 0..2u8 {
        let _ = queue_receive_blocking(sem, &mut [], PORT_MAX_DELAY);
        let _ = queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY);

        /* Pulse EXTCOMIN (PD04) to invert LCD VCOM polarity. */
        mmio_write(GPIO_PORTD_DOUT, PIN_EXTCOMIN);
        mmio_write(GPIO_PORTD_DOUT, 0);

        // SAFETY: Critical section around UART log line from task context.
        unsafe { vTaskEnterCritical() };
        uart_puts(b"TASK_B VCOM=");
        uart_putc(b'1' + round);
        uart_putc(b'\n');
        // SAFETY: Matches vTaskEnterCritical above.
        unsafe { vTaskExitCritical() };

        let _ = queue_send_blocking(mtx, &[], 0, false);
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(2) };
    }

    loop {
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    mmio_write(CMU_SYSCLKCTRL, 1);

    /* Configure USART1 UART console. */
    mmio_write(USART1_EN, USART_EN_EN);
    mmio_write(USART1_CMD, USART_CMD_TXEN);

    /* Configure PA00 (DISP), PC03 (SCS), PD04 (EXTCOMIN) as push-pull outputs. */
    mmio_write(GPIO_PORTA_MODEL, 4 << 0);
    mmio_write(GPIO_PORTC_MODEL, 4 << 12);
    mmio_write(GPIO_PORTD_MODEL, 4 << 16);
    mmio_write(GPIO_PORTC_DOUT, 0);
    mmio_write(GPIO_PORTD_DOUT, 0);
    mmio_write(GPIO_PORTA_DOUT, PIN_DISP);

    /* Configure USART0 as synchronous SPI master (LSB-first, CTRL.MSBF = 0). */
    mmio_write(USART0_EN, USART_EN_EN);
    mmio_write(USART0_CTRL, USART_CTRL_SYNC);
    mmio_write(
        USART0_CMD,
        USART_CMD_RXEN | USART_CMD_TXEN | USART_CMD_MASTEREN,
    );

    // SAFETY: Configures SysTick reload for 64 MHz EFR32MG21 before scheduler start.
    unsafe { vPortConfigureSysTick(EFR32MG21_CPU_HZ, EFR32MG21_TICK_HZ) };
    uart_puts(b"EFR32MG21_LCD_CM33_BOOT\n");

    let mtx = with_kernel(|k| k.create_mutex().expect("create spi mutex"));
    let sem = with_kernel(|k| k.create_binary_semaphore().expect("create round sem"));
    SPI_MTX_RAW.store(mtx.to_raw_u32(), Ordering::Release);
    ROUND_SEM_RAW.store(sem.to_raw_u32(), Ordering::Release);

    // SAFETY: Task entry points and static names live for the duration of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(task_b),
            c"task_b".as_ptr(),
            256,
            core::ptr::null_mut(),
            1 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(task_a),
            c"task_a".as_ptr(),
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
pub unsafe extern "C" fn Reset_Handler() -> ! {
    // SAFETY: Linker script symbols bracket `.data` (FLASH -> SRAM) and `.bss` (SRAM).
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

#[repr(transparent)]
pub struct VectorEntry(*const c_void);

// SAFETY: Vector table entries are immutable function/stack addresses in FLASH.
unsafe impl Sync for VectorEntry {}

impl VectorEntry {
    const fn null() -> Self {
        Self(core::ptr::null())
    }
}

#[unsafe(link_section = ".vectors")]
#[used]
#[unsafe(no_mangle)]
pub static VECTORS: [VectorEntry; 64] = {
    let mut table = [const { VectorEntry::null() }; 64];
    table[0] = VectorEntry(addr_of!(__stack_top).cast::<c_void>());
    table[1] = VectorEntry(Reset_Handler as *const c_void);
    table[2] = VectorEntry(default_handler as *const c_void);
    table[3] = VectorEntry(default_handler as *const c_void);
    table[4] = VectorEntry(default_handler as *const c_void);
    table[5] = VectorEntry(default_handler as *const c_void);
    table[6] = VectorEntry(default_handler as *const c_void);
    table[11] = VectorEntry(SVC_Handler as *const c_void);
    table[14] = VectorEntry(PendSV_Handler as *const c_void);
    table[15] = VectorEntry(SysTick_Handler as *const c_void);
    table
};
