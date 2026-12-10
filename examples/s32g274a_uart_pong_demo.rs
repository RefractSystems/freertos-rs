//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M7 UART ping-pong responder for `nxp/s32g274a` (`T-17231`).
//!
//! Receives `PING_UART_<round>\n` over `LINFLEXD1` (`0x401CC000`, PDES `sim_uart_0`), echoes
//! `PONG_UART_<round>\n` back to `nxp/s32k344`, and logs progress on `LINFLEXD0` (`0x401C8000`).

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

const LINFLEXD0_BASE: u32 = 0x401C_8000;
const LINFLEXD1_BASE: u32 = 0x401C_C000;
const REG_LINCR1_OFF: u32 = 0x00;
const REG_UARTCR_OFF: u32 = 0x10;
const REG_UARTSR_OFF: u32 = 0x14;
const REG_BDRL_OFF: u32 = 0x38;
const REG_BDRM_OFF: u32 = 0x3C;

const LINCR1_INIT: u32 = 0x01;
const UARTCR_UART: u32 = 0x01;
const UARTCR_WL0: u32 = 0x02;
const UARTCR_TXEN: u32 = 0x10;
const UARTCR_RXEN: u32 = 0x20;
const UARTSR_DTFTFF: u32 = 0x02;
const UARTSR_DRFRFE: u32 = 0x04;
const UARTSR_RMB: u32 = 0x0200;

const S32G274A_CPU_HZ: u32 = 400_000_000;
const S32G274A_TICK_HZ: u32 = 1000;
const SCB_CPACR: u32 = 0xE000_ED88;

static PING_QUEUE_RAW: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid S32G274A LINFlexD / SCB MMIO addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid S32G274A LINFlexD / SCB MMIO addresses.
    unsafe { read_volatile(addr as *const u32) }
}

#[inline(always)]
fn write_u8(addr: u32, val: u8) {
    // SAFETY: Caller passes valid S32G274A LINFlexD BDRL byte-lane address.
    unsafe { write_volatile(addr as *mut u8, val) };
}

fn linflexd_init(base: u32, enable_rx: bool) {
    mmio_write(base + REG_LINCR1_OFF, LINCR1_INIT);
    let mut uartcr = UARTCR_UART | UARTCR_WL0 | UARTCR_TXEN;
    if enable_rx {
        uartcr |= UARTCR_RXEN;
    }
    mmio_write(base + REG_UARTCR_OFF, uartcr);
    mmio_write(base + REG_LINCR1_OFF, 0);
}

fn linflexd_putc(base: u32, byte: u8) {
    write_u8(base + REG_BDRL_OFF, byte);
    while (mmio_read(base + REG_UARTSR_OFF) & UARTSR_DTFTFF) == 0 {}
    mmio_write(base + REG_UARTSR_OFF, UARTSR_DTFTFF);
}

fn linflexd_puts(base: u32, bytes: &[u8]) {
    for &b in bytes {
        linflexd_putc(base, b);
    }
}

fn console_puts(bytes: &[u8]) {
    // SAFETY: Critical section around LINFLEXD0 console log line from task context.
    unsafe { vTaskEnterCritical() };
    linflexd_puts(LINFLEXD0_BASE, bytes);
    // SAFETY: Matches vTaskEnterCritical above.
    unsafe { vTaskExitCritical() };
}

extern "C" fn uart_rx_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(PING_QUEUE_RAW.load(Ordering::Acquire)).expect("ping queue");
    let mut buf = [0u8; 32];
    let mut len = 0usize;

    loop {
        while (mmio_read(LINFLEXD1_BASE + REG_UARTSR_OFF) & UARTSR_DRFRFE) != 0 {
            let ch = (mmio_read(LINFLEXD1_BASE + REG_BDRM_OFF) & 0xFF) as u8;
            mmio_write(LINFLEXD1_BASE + REG_UARTSR_OFF, UARTSR_DRFRFE | UARTSR_RMB);
            if ch == b'\n' {
                if len >= 11 && &buf[0..10] == b"PING_UART_" {
                    let msg = [buf[10], 0, 0, 0];
                    let _ = queue_send_blocking(q, &msg, 0, false);
                }
                len = 0;
            } else if len < buf.len() - 1 {
                buf[len] = ch;
                len += 1;
            } else {
                len = 0;
            }
        }
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(1) };
    }
}

extern "C" fn uart_pong_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(PING_QUEUE_RAW.load(Ordering::Acquire)).expect("ping queue");
    loop {
        let mut msg = [0u8; 4];
        let _ = queue_receive_blocking(q, &mut msg, PORT_MAX_DELAY);
        let round_ch = msg[0];
        let mut reply = *b"PONG_UART_0\n";
        reply[10] = round_ch;
        // Pace below S32K344 LPUART's 4-byte hardware RX FIFO depth while RX task polls at 1 kHz.
        for chunk in reply.chunks(2) {
            linflexd_puts(LINFLEXD1_BASE, chunk);
            // SAFETY: Delay called from running FreeRTOS task.
            unsafe { vTaskDelay(1) };
        }

        let mut log = *b"S32G274A_UART_PONG_TX=0\n";
        log[22] = round_ch;
        console_puts(&log);
    }
}

pub fn main() {
    mmio_write(SCB_CPACR, mmio_read(SCB_CPACR) | (0xF << 20));
    linflexd_init(LINFLEXD0_BASE, false);
    linflexd_init(LINFLEXD1_BASE, true);
    // SAFETY: Configures SysTick from S32G274A 400 MHz CPU clock before scheduler start.
    unsafe { vPortConfigureSysTick(S32G274A_CPU_HZ, S32G274A_TICK_HZ) };
    linflexd_puts(LINFLEXD0_BASE, b"S32G274A_UART_RUST_BOOT\n");

    let q_raw = with_kernel(|k| k.create_queue(4, 4).expect("create queue").to_raw_u32());
    PING_QUEUE_RAW.store(q_raw, Ordering::Release);

    // SAFETY: Task entries, names, and stack depths are valid before scheduler start.
    unsafe {
        let _ = xTaskCreate(
            Some(uart_rx_task),
            b"UART_RX\0".as_ptr(),
            256,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(uart_pong_task),
            b"UART_PONG\0".as_ptr(),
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
    static __data_load__: u32;
    static mut __data_start__: u32;
    static mut __data_end__: u32;
    static mut __bss_start__: u32;
    static mut __bss_end__: u32;
    fn vPortConfigureSysTick(cpu_clock_hz: u32, tick_rate_hz: u32);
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
        let mut src = addr_of!(__data_load__);
        let mut dst = addr_of_mut!(__data_start__);
        let data_end = addr_of_mut!(__data_end__);
        while dst < data_end {
            write_volatile(dst, read_volatile(src));
            src = src.add(1);
            dst = dst.add(1);
        }

        let mut bss = addr_of_mut!(__bss_start__);
        let bss_end = addr_of_mut!(__bss_end__);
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
pub static VECTORS: [VectorEntry; 16] = {
    let mut table = [const { VectorEntry::null() }; 16];
    table[0] = VectorEntry(0x2002_0000usize as *const c_void);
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
