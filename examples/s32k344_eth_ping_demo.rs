//! Pure-Rust `#![no_std]` FreeRTOS Cortex-M7 Ethernet ping-pong initiator for `nxp/s32k344` (`T-17232`).
//!
//! Drives `nxp-s32k3-gmac` (`0x4048_0000`), sends two 802.3 `PING_ETH_<round>` frames to
//! `nxp/s32g274a` (`nxp-s32g-pfe`), receives matching `PONG_ETH_<round>` replies, and logs via `LPUART2`.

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

const GMAC_BASE: u32 = 0x4048_0000;
const GMAC_MACCR: u32 = GMAC_BASE + 0x0000;
const GMAC_DMACTXCR: u32 = GMAC_BASE + 0x1104;
const GMAC_DMACRXCR: u32 = GMAC_BASE + 0x1108;
const GMAC_DMACTXDLAR: u32 = GMAC_BASE + 0x1114;
const GMAC_DMACRXDLAR: u32 = GMAC_BASE + 0x111C;
const GMAC_DMACTXDTPR: u32 = GMAC_BASE + 0x1120;
const GMAC_DMACRXDTPR: u32 = GMAC_BASE + 0x1128;
const GMAC_DMACTXRLR: u32 = GMAC_BASE + 0x112C;
const GMAC_DMACRXRLR: u32 = GMAC_BASE + 0x1130;

const MACCR_RE: u32 = 1 << 0;
const MACCR_TE: u32 = 1 << 1;
const DMACTXCR_ST: u32 = 1 << 0;
const DMACRXCR_SR: u32 = 1 << 0;
const DES3_OWN: u32 = 1 << 31;
const DES3_FD: u32 = 1 << 29;
const DES3_LD: u32 = 1 << 28;
const RDES3_PL_MASK: u32 = 0x7FFF;

/* High DTCM DMA region (well above .data/.bss and well below 0x2002_0000 stack). */
const TX_RING: u32 = 0x2001_8000;
const RX_RING: u32 = 0x2001_8100;
const TX_BUF: u32 = 0x2001_9000;
const RX_BUF0: u32 = 0x2001_A000;
const RING_DESCS: u32 = 4;
const DESC_BYTES: u32 = 16;
const RX_BUF_BYTES: u32 = 0x600;
const FRAME_LEN: u32 = 60;

const S32K344_CPU_HZ: u32 = 160_000_000;
const S32K344_TICK_HZ: u32 = 1000;
const SCB_CPACR: u32 = 0xE000_ED88;

static RX_QUEUE_RAW: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
fn mmio_write(addr: u32, val: u32) {
    // SAFETY: Caller passes valid S32K344 MMIO or DTCM DMA descriptor addresses.
    unsafe { write_volatile(addr as *mut u32, val) };
}

#[inline(always)]
fn mmio_read(addr: u32) -> u32 {
    // SAFETY: Caller passes valid S32K344 MMIO or DTCM DMA descriptor addresses.
    unsafe { read_volatile(addr as *const u32) }
}

#[inline(always)]
fn write_u8(addr: u32, val: u8) {
    // SAFETY: Caller passes valid DTCM frame buffer addresses.
    unsafe { write_volatile(addr as *mut u8, val) };
}

#[inline(always)]
fn read_u8(addr: u32) -> u8 {
    // SAFETY: Caller passes valid DTCM frame buffer addresses.
    unsafe { read_volatile(addr as *const u8) }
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

fn desc_addr(ring: u32, idx: u32, word: u32) -> u32 {
    ring + idx * DESC_BYTES + word * 4
}

fn gmac_init() {
    for i in 0..RING_DESCS {
        mmio_write(desc_addr(RX_RING, i, 0), RX_BUF0 + i * RX_BUF_BYTES);
        mmio_write(desc_addr(RX_RING, i, 1), 0);
        mmio_write(desc_addr(RX_RING, i, 2), 0);
        mmio_write(desc_addr(RX_RING, i, 3), DES3_OWN);
    }
    mmio_write(GMAC_DMACRXDLAR, RX_RING);
    mmio_write(GMAC_DMACRXRLR, RING_DESCS - 1);
    mmio_write(GMAC_DMACRXDTPR, RX_RING + RING_DESCS * DESC_BYTES);
    mmio_write(GMAC_DMACRXCR, DMACRXCR_SR | (RX_BUF_BYTES << 1));

    mmio_write(GMAC_DMACTXDLAR, TX_RING);
    mmio_write(GMAC_DMACTXRLR, RING_DESCS - 1);
    mmio_write(GMAC_DMACTXCR, DMACTXCR_ST);

    mmio_write(GMAC_MACCR, MACCR_TE | MACCR_RE);
}

fn build_ping_frame(buf: u32, round: u32) {
    let dst = [0x02u8, 0x00, 0x00, 0x00, 0x00, 0x02];
    let src = [0x02u8, 0x00, 0x00, 0x00, 0x00, 0x01];
    for (i, &b) in dst.iter().enumerate() {
        write_u8(buf + i as u32, b);
    }
    for (i, &b) in src.iter().enumerate() {
        write_u8(buf + 6 + i as u32, b);
    }
    write_u8(buf + 12, 0x88);
    write_u8(buf + 13, 0xB5);
    let tag = b"PING_ETH_";
    for (i, &b) in tag.iter().enumerate() {
        write_u8(buf + 14 + i as u32, b);
    }
    write_u8(buf + 23, b'0' + (round as u8));
    for i in 24..FRAME_LEN {
        write_u8(buf + i, 0);
    }
}

fn tx_frame(idx: u32, buf: u32, len: u32) {
    mmio_write(desc_addr(TX_RING, idx, 0), buf);
    mmio_write(desc_addr(TX_RING, idx, 1), 0);
    mmio_write(desc_addr(TX_RING, idx, 2), len);
    mmio_write(desc_addr(TX_RING, idx, 3), DES3_OWN | DES3_FD | DES3_LD);
    mmio_write(
        GMAC_DMACTXDTPR,
        TX_RING + ((idx + 1) % RING_DESCS) * DESC_BYTES,
    );
}

extern "C" fn eth_rx_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(RX_QUEUE_RAW.load(Ordering::Acquire)).expect("rx queue");
    loop {
        for i in 0..RING_DESCS {
            let d3 = mmio_read(desc_addr(RX_RING, i, 3));
            if (d3 & DES3_OWN) == 0 && (d3 & RDES3_PL_MASK) != 0 {
                let buf = RX_BUF0 + i * RX_BUF_BYTES;
                let mut tag = [0u8; 10];
                for (k, slot) in tag.iter_mut().enumerate() {
                    *slot = read_u8(buf + 14 + k as u32);
                }
                mmio_write(desc_addr(RX_RING, i, 0), buf);
                mmio_write(desc_addr(RX_RING, i, 3), DES3_OWN);
                if &tag[0..9] == b"PONG_ETH_" {
                    let msg = [tag[9], 0, 0, 0];
                    let _ = queue_send_blocking(q, &msg, 0, false);
                }
            }
        }
        // SAFETY: Delay called from running FreeRTOS task.
        unsafe { vTaskDelay(1) };
    }
}

extern "C" fn eth_tx_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(RX_QUEUE_RAW.load(Ordering::Acquire)).expect("rx queue");
    // SAFETY: Delay called from running FreeRTOS task.
    unsafe { vTaskDelay(3) };

    for round in 0..2u32 {
        build_ping_frame(TX_BUF, round);
        tx_frame(round % RING_DESCS, TX_BUF, FRAME_LEN);

        uart_puts(b"S32K344_ETH_PING=");
        let digit = [b'0' + (round as u8), b'\n'];
        uart_puts(&digit);

        let mut rx_buf = [0u8; 4];
        let _ = queue_receive_blocking(q, &mut rx_buf, PORT_MAX_DELAY);
        if rx_buf[0] == b'0' + (round as u8) {
            uart_puts(b"S32K344_ETH_PONG_OK=");
            uart_puts(&digit);
        } else {
            uart_puts(b"S32K344_ETH_PONG_ERR\n");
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
    gmac_init();

    // SAFETY: Configures SysTick reload for 160 MHz S32K344 before scheduler start.
    unsafe { vPortConfigureSysTick(S32K344_CPU_HZ, S32K344_TICK_HZ) };
    uart_puts(b"S32K344_ETH_RUST_BOOT\n");

    let q = with_kernel(|k| k.create_queue(4, 4).expect("create rx queue"));
    RX_QUEUE_RAW.store(q.to_raw_u32(), Ordering::Release);

    // SAFETY: Task entry points and static names live for the duration of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(eth_rx_task),
            c"eth_rx".as_ptr(),
            256,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(eth_tx_task),
            c"eth_tx".as_ptr(),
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
