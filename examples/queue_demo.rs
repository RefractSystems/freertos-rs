//! Pure-Rust `#![no_std]` FreeRTOS queue demo exercising `freertos_rs` queue APIs.

#![no_std]

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    queue_receive_blocking, queue_send_blocking, vTaskDelay, vTaskStartScheduler, with_kernel,
    xTaskCreate,
};
use freertos_rs::kernel::GenHandle;
use freertos_rs::queue::{IsrToken, QueueKind, QueueRef};
use freertos_rs::types::{PORT_MAX_DELAY, UBaseType};

unsafe extern "C" {
    fn board_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

static DYN_QUEUE_RAW: AtomicU32 = AtomicU32::new(0);

extern "C" fn consumer_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(DYN_QUEUE_RAW.load(Ordering::Acquire))
        .expect("dynamic queue handle valid");
    loop {
        let mut buf = [0u8; 4];
        if queue_receive_blocking(q, &mut buf, PORT_MAX_DELAY) {
            let val = u32::from_le_bytes(buf);
            if val == 1 {
                uart_puts(b"CONS_RECV=1\n\0");
            } else if val == 2 {
                uart_puts(b"CONS_RECV=2\n\0");
            }
        }
    }
}

extern "C" fn producer_task(_arg: *mut c_void) {
    let q = GenHandle::from_raw_u32(DYN_QUEUE_RAW.load(Ordering::Acquire))
        .expect("dynamic queue handle valid");

    uart_puts(b"PROD_SEND_1\n\0");
    let _ = queue_send_blocking(q, &1u32.to_le_bytes(), PORT_MAX_DELAY, false);

    uart_puts(b"PROD_SEND_2\n\0");
    let _ = queue_send_blocking(q, &2u32.to_le_bytes(), PORT_MAX_DELAY, false);

    uart_puts(b"PROD_DONE\n\0");
    loop {
        // SAFETY: Delay is called from a running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe { board_init() };

    let isr_ok = with_kernel(|k| {
        let static_q = k
            .create_queue_with_kind(2, 4, QueueKind::Base)
            .expect("create static queue");
        let isr = IsrToken::new();
        let tx = 0xCAFE_BABEu32.to_le_bytes();
        let mut rx = [0u8; 4];
        let mut qref = QueueRef::new(k, static_q);
        let sent = qref.send_from_isr(&isr, &tx).is_ok();
        let recvd = qref.receive_from_isr(&isr, &mut rx).is_ok();
        sent && recvd && rx == tx
    });
    if isr_ok {
        uart_puts(b"ISR_STATIC_OK\n\0");
    }

    let dyn_q = with_kernel(|k| k.create_queue(2, 4).expect("create dynamic queue"));
    DYN_QUEUE_RAW.store(dyn_q.to_raw_u32(), Ordering::Release);

    // SAFETY: Task entry points and static names are valid for the lifetime of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(consumer_task),
            c"CONS".as_ptr(),
            256,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(producer_task),
            c"PROD".as_ptr(),
            256,
            core::ptr::null_mut(),
            1 as UBaseType,
            core::ptr::null_mut(),
        );
        vTaskStartScheduler();
    }

    0
}
