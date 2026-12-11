//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M33 + ST7735S SPI LCD board demo
//! for `gigadevice/gd32w515`.
//!
//! Unlike `tests/gd32w515_rs_guest.c` (which compiles a C guest against
//! `freertos-rs`'s C-ABI staticlib), this example writes the vector table,
//! `Reset_Handler`, peripheral MMIO drivers, and FreeRTOS tasks directly in
//! `#![no_std]` Rust using `freertos_rs`.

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

/* GD32W515 peripheral bases (SVD-derived). */
const RCU_BASE: u32 = 0x4002_3800;
const RCU_AHB1EN: u32 = RCU_BASE + 0x30;
const RCU_APB2EN: u32 = RCU_BASE + 0x44;

const USART0_BASE: u32 = 0x4000_4800;
const USART0_CTL0: u32 = USART0_BASE + 0x00;
const USART0_TDATA: u32 = USART0_BASE + 0x28;

const GPIOA_BASE: u32 = 0x4002_0000;
const GPIOA_CTL: u32 = GPIOA_BASE + 0x00;
const GPIOA_BOP: u32 = GPIOA_BASE + 0x18;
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
const PIN_DC: u32 = 1 << 5; /* PA5 */
const PIN_BLK: u32 = 1 << 7; /* PA7 */
const PIN_RES: u32 = 1 << 1; /* PB1 */
const PIN_LED: u32 = 1 << 0; /* PB0 */

/* ST7735S commands (matching assets/parts/sitronix/vendor/display_st7735r.h). */
const ST7735_RDDID: u8 = 0x04;
const ST7735_RDDST: u8 = 0x09;
const ST7735_SLEEP_OUT: u8 = 0x11;
const ST7735_DISP_ON: u8 = 0x29;
const ST7735_CASET: u8 = 0x2A;
const ST7735_RASET: u8 = 0x2B;
const ST7735_RAMWR: u8 = 0x2C;
const ST7735_RAMRD: u8 = 0x2E;
const ST7735_MADCTL: u8 = 0x36;
const ST7735_COLMOD: u8 = 0x3A;

const GD32W515_CPU_HZ: u32 = 25_000_000;
const GD32W515_TICK_HZ: u32 = 1000;

static SPI_MTX_RAW: AtomicU32 = AtomicU32::new(0);
static ROUND_SEM_RAW: AtomicU32 = AtomicU32::new(0);

const ROUND_PIXELS: [[u8; 4]; 3] = [
    [0xF8, 0x00, 0x07, 0xE0],
    [0x00, 0x1F, 0xFF, 0xE0],
    [0xA5, 0x5A, 0x5A, 0xA5],
];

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

fn uart_putc(c: u8) {
    mmio_write(USART0_TDATA, c as u32);
}

fn uart_puts(s: &[u8]) {
    for &b in s {
        uart_putc(b);
    }
}

fn uart_put_hex8(v: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    uart_putc(HEX[((v >> 4) & 0x0F) as usize]);
    uart_putc(HEX[(v & 0x0F) as usize]);
}

fn spi_xfer(tx: u8) -> u8 {
    while (mmio_read(SPI0_STAT) & (1 << 1)) == 0 {}
    mmio_write(SPI0_DATA, tx as u32);
    while (mmio_read(SPI0_STAT) & (1 << 0)) == 0 {}
    (mmio_read(SPI0_DATA) & 0xFF) as u8
}

fn lcd_cmd(cmd: u8) {
    mmio_write(GPIOA_BC, PIN_DC);
    let _ = spi_xfer(cmd);
}

fn lcd_data_out(buf: &[u8]) {
    mmio_write(GPIOA_BOP, PIN_DC);
    for &b in buf {
        let _ = spi_xfer(b);
    }
}

fn lcd_data_in(out: &mut [u8]) {
    mmio_write(GPIOA_BOP, PIN_DC);
    for slot in out.iter_mut() {
        *slot = spi_xfer(0x00);
    }
}

fn lcd_set_window_0_1() {
    lcd_cmd(ST7735_CASET);
    lcd_data_out(&[0x00, 0x00, 0x00, 0x01]);
    lcd_cmd(ST7735_RASET);
    lcd_data_out(&[0x00, 0x00, 0x00, 0x00]);
}

extern "C" fn task_a(_arg: *mut c_void) {
    let mtx = GenHandle::from_raw_u32(SPI_MTX_RAW.load(Ordering::Acquire)).expect("mtx handle");
    let sem = GenHandle::from_raw_u32(ROUND_SEM_RAW.load(Ordering::Acquire)).expect("sem handle");

    for (r, pixels) in ROUND_PIXELS.iter().enumerate() {
        let _ = queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY);
        mmio_write(GPIOA_BC, PIN_NSS);
        lcd_set_window_0_1();
        lcd_cmd(ST7735_RAMWR);
        lcd_data_out(pixels);
        mmio_write(GPIOA_BOP, PIN_NSS);

        if (r & 1) != 0 {
            mmio_write(GPIOB_BOP, PIN_LED);
        } else {
            mmio_write(GPIOB_BC, PIN_LED);
        }

        // SAFETY: Critical section around UART log line from task context.
        unsafe { vTaskEnterCritical() };
        uart_puts(b"TASK_A ROUND=");
        uart_putc(b'0' + (r as u8));
        uart_puts(b" PIX=");
        for &b in pixels {
            uart_put_hex8(b);
        }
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

    for _ in 0..ROUND_PIXELS.len() {
        let _ = queue_receive_blocking(sem, &mut [], PORT_MAX_DELAY);
        let _ = queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY);

        let mut id = [0u8; 3];
        let mut st = [0u8; 4];
        let mut rd = [0u8; 5];

        mmio_write(GPIOA_BC, PIN_NSS);
        lcd_cmd(ST7735_RDDID);
        lcd_data_in(&mut id);
        lcd_cmd(ST7735_RDDST);
        lcd_data_in(&mut st);
        lcd_set_window_0_1();
        lcd_cmd(ST7735_RAMRD);
        lcd_data_in(&mut rd);
        mmio_write(GPIOA_BOP, PIN_NSS);

        // SAFETY: Critical section around UART log line from task context.
        unsafe { vTaskEnterCritical() };
        uart_puts(b"TASK_B ID=");
        for &b in &id {
            uart_put_hex8(b);
        }
        uart_puts(b" ST=");
        for &b in &st {
            uart_put_hex8(b);
        }
        uart_puts(b" RAM=");
        for &b in &rd[1..5] {
            uart_put_hex8(b);
        }
        uart_putc(b'\n');
        // SAFETY: Matches vTaskEnterCritical above.
        unsafe { vTaskExitCritical() };

        let _ = queue_send_blocking(mtx, &[], 0, false);
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(2) };
    }

    let mut led_on = false;
    loop {
        led_on = !led_on;
        if led_on {
            mmio_write(GPIOB_BOP, PIN_LED);
        } else {
            mmio_write(GPIOB_BC, PIN_LED);
        }
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(250) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    /* Enable GPIOA/GPIOB and keep SRAM0..3 clocks enabled in RCU_AHB1EN. */
    let ahb1en = mmio_read(RCU_AHB1EN);
    mmio_write(RCU_AHB1EN, ahb1en | 0x000F_0003);
    let apb2en = mmio_read(RCU_APB2EN);
    mmio_write(RCU_APB2EN, apb2en | 0x0000_5000);

    mmio_write(USART0_CTL0, 0x09); /* UEN | TEN */

    /* Configure PA4/PA5/PA7 and PB0/PB1 as outputs via RMW (preserving SWD PA13/PA14); deassert RES/NSS, enable BLK. */
    let gpioa_ctl = mmio_read(GPIOA_CTL) & !((0b11 << 8) | (0b11 << 10) | (0b11 << 14));
    mmio_write(GPIOA_CTL, gpioa_ctl | (1 << 8) | (1 << 10) | (1 << 14));
    let gpiob_ctl = mmio_read(GPIOB_CTL) & !((0b11 << 0) | (0b11 << 2));
    mmio_write(GPIOB_CTL, gpiob_ctl | (1 << 0) | (1 << 2));
    mmio_write(GPIOB_BOP, PIN_RES);
    mmio_write(GPIOA_BOP, PIN_NSS | PIN_BLK);

    /* SPI0 master, 8-bit, SWNSSEN=1/SWNSS=1, NSSDRV=0 */
    mmio_write(SPI0_CTL1, 0);
    mmio_write(SPI0_CTL0, 0x0344);

    /* Initialize ST7735S over 4-wire SPI. */
    mmio_write(GPIOA_BC, PIN_NSS);
    lcd_cmd(ST7735_SLEEP_OUT);
    lcd_cmd(ST7735_COLMOD);
    lcd_data_out(&[0x05]);
    lcd_cmd(ST7735_MADCTL);
    lcd_data_out(&[0xC8]);
    lcd_cmd(ST7735_DISP_ON);
    mmio_write(GPIOA_BOP, PIN_NSS);

    // SAFETY: Configures SysTick reload for 25 MHz GD32W515 before scheduler start.
    unsafe { vPortConfigureSysTick(GD32W515_CPU_HZ, GD32W515_TICK_HZ) };
    uart_puts(b"GD32W515_LCD_CM33_BOOT\n");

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
