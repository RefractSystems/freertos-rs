//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M7 FlexCAN ping-pong initiator for `nxp/s32k344` (`T-17230`).
//!
//! Sends two `PING` frames (`0x5049_4E47`, `round`) on CAN ID `0x123` to `nxp/s32g274a`,
//! receives matching `PONG` replies (`0x504F_4E47`, `round`) on ID `0x321`, and logs via `LPUART2`.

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

const LPUART2_BASE: u32 = 0x4033_0000;
const LPUART2_STAT: u32 = LPUART2_BASE + 0x14;
const LPUART2_CTRL: u32 = LPUART2_BASE + 0x18;
const LPUART2_DATA: u32 = LPUART2_BASE + 0x1C;
const LPUART_STAT_TDRE: u32 = 1 << 23;
const LPUART_CTRL_TE: u32 = 1 << 19;
const LPUART_CTRL_RE: u32 = 1 << 18;

const FLEXCAN0_BASE: u32 = 0x4030_4000;
const FLEXCAN_MCR: u32 = FLEXCAN0_BASE + 0x00;
const FLEXCAN_RXMGMASK: u32 = FLEXCAN0_BASE + 0x10;
const FLEXCAN_IFLAG1: u32 = FLEXCAN0_BASE + 0x30;
const FLEXCAN_MB0_CS: u32 = FLEXCAN0_BASE + 0x80;
const FLEXCAN_MB0_ID: u32 = FLEXCAN0_BASE + 0x84;
const FLEXCAN_MB0_DATA0: u32 = FLEXCAN0_BASE + 0x88;
const FLEXCAN_MB0_DATA1: u32 = FLEXCAN0_BASE + 0x8C;
const FLEXCAN_MB1_CS: u32 = FLEXCAN0_BASE + 0x90;
const FLEXCAN_MB1_ID: u32 = FLEXCAN0_BASE + 0x94;
const FLEXCAN_MB1_DATA0: u32 = FLEXCAN0_BASE + 0x98;
const FLEXCAN_MB1_DATA1: u32 = FLEXCAN0_BASE + 0x9C;

const PING_TAG: u32 = 0x5049_4E47; /* "PING" */
const PONG_TAG: u32 = 0x504F_4E47; /* "PONG" */
const S32K344_CPU_HZ: u32 = 160_000_000;
const S32K344_TICK_HZ: u32 = 1000;
const SCB_CPACR: u32 = 0xE000_ED88;

static RX_QUEUE_RAW: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid S32K344 MMIO register addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid S32K344 MMIO register addresses.
    unsafe { read_volatile(addr as *const u32) }
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Critical section around UART log line from task context.
    unsafe { vTaskEnterCritical() };
    for &b in s {
        while (mmio_read(LPUART2_STAT) & LPUART_STAT_TDRE) == 0 {}
        mmio_write(LPUART2_DATA, b as u32);
    }
    // SAFETY: Matches vTaskEnterCritical above.
    unsafe { vTaskExitCritical() };
}

extern "C" fn can_rx_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(RX_QUEUE_RAW.load(Ordering::Acquire)).expect("rx queue");
    loop {
        if (mmio_read(FLEXCAN_IFLAG1) & (1 << 1)) != 0 {
            let d0 = mmio_read(FLEXCAN_MB1_DATA0);
            let d1 = mmio_read(FLEXCAN_MB1_DATA1);
            mmio_write(FLEXCAN_IFLAG1, 1 << 1);
            mmio_write(FLEXCAN_MB1_CS, 0x0400_0000);
            let mut payload = [0u8; 8];
            payload[0..4].copy_from_slice(&d0.to_le_bytes());
            payload[4..8].copy_from_slice(&d1.to_le_bytes());
            let _ = queue_send_blocking(q, &payload, 0, false);
        }
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(1) };
    }
}

extern "C" fn can_tx_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(RX_QUEUE_RAW.load(Ordering::Acquire)).expect("rx queue");
    // SAFETY: Delay called from running FreeRTOS task.
    unsafe { vTaskDelay(3) };

    for round in 0..2u32 {
        mmio_write(FLEXCAN_MB0_ID, 0x123 << 18);
        mmio_write(FLEXCAN_MB0_DATA0, PING_TAG);
        mmio_write(FLEXCAN_MB0_DATA1, round);
        mmio_write(FLEXCAN_MB0_CS, 0x0C08_0000); /* TX_DATA, DLC=8 */

        uart_puts(b"S32K344_CAN_PING=");
        let digit = [b'0' + (round as u8), b'\n'];
        uart_puts(&digit);

        let mut rx_buf = [0u8; 8];
        let _ = queue_receive_blocking(q, &mut rx_buf, PORT_MAX_DELAY);
        let rx0 = u32::from_le_bytes([rx_buf[0], rx_buf[1], rx_buf[2], rx_buf[3]]);
        let rx1 = u32::from_le_bytes([rx_buf[4], rx_buf[5], rx_buf[6], rx_buf[7]]);
        if rx0 == PONG_TAG && rx1 == round {
            uart_puts(b"S32K344_CAN_PONG_OK=");
            uart_puts(&digit);
        } else {
            uart_puts(b"S32K344_CAN_PONG_ERR\n");
        }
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
    /* Enable CP10/CP11 full access for ARM_CM4F lazy stacking in PendSV/SVC. */
    mmio_write(SCB_CPACR, mmio_read(SCB_CPACR) | (0xF << 20));
    mmio_write(LPUART2_CTRL, LPUART_CTRL_TE | LPUART_CTRL_RE);
    mmio_write(FLEXCAN_MCR, 0x0002_000F); /* SRXDIS=1, MAXMB=15 */
    mmio_write(FLEXCAN_RXMGMASK, 0x1FFF_FFFF);
    mmio_write(FLEXCAN_MB1_ID, 0x321 << 18);
    mmio_write(FLEXCAN_MB1_CS, 0x0400_0000); /* RX_EMPTY */

    // SAFETY: Configures SysTick reload for 160 MHz S32K344 before scheduler start.
    unsafe { vPortConfigureSysTick(S32K344_CPU_HZ, S32K344_TICK_HZ) };
    uart_puts(b"S32K344_CAN_RUST_BOOT\n");

    let q = with_kernel(|k| k.create_queue(4, 8).expect("create rx queue"));
    RX_QUEUE_RAW.store(q.to_raw_u32(), Ordering::Release);

    // SAFETY: Task entry points and static names live for the duration of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(can_rx_task),
            c"can_rx".as_ptr(),
            256,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(can_tx_task),
            c"can_tx".as_ptr(),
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
    // SAFETY: Linker script symbols bracket `.data` (FLASH -> DTCM) and `.bss` (DTCM).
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
