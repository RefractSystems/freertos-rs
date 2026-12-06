//! Pure-Rust `#![no_std]` FreeRTOS sync (mutex/semaphore) demo.

#![no_std]

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    queue_receive_blocking, queue_send_blocking, vTaskDelay, vTaskStartScheduler, with_kernel,
    xTaskCreate,
};
use freertos_rs::kernel::GenHandle;
use freertos_rs::types::{PORT_MAX_DELAY, UBaseType};

unsafe extern "C" {
    fn board_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

static SEM_RAW: AtomicU32 = AtomicU32::new(0);
static MTX_RAW: AtomicU32 = AtomicU32::new(0);

extern "C" fn high_task(_arg: *mut c_void) {
    let sem = GenHandle::from_raw_u32(SEM_RAW.load(Ordering::Acquire)).expect("sem handle valid");
    let mtx = GenHandle::from_raw_u32(MTX_RAW.load(Ordering::Acquire)).expect("mtx handle valid");

    uart_puts(b"HIGH_WAIT_SEM\n\0");
    if queue_receive_blocking(sem, &mut [], PORT_MAX_DELAY) {
        uart_puts(b"HIGH_GOT_SEM\n\0");
    }
    if queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY) {
        uart_puts(b"HIGH_GOT_MTX\n\0");
        let _ = queue_send_blocking(mtx, &[], 0, false);
        uart_puts(b"SYNC_DONE\n\0");
    }
    loop {
        // SAFETY: Delay is called from a running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

extern "C" fn low_task(_arg: *mut c_void) {
    let sem = GenHandle::from_raw_u32(SEM_RAW.load(Ordering::Acquire)).expect("sem handle valid");
    let mtx = GenHandle::from_raw_u32(MTX_RAW.load(Ordering::Acquire)).expect("mtx handle valid");

    if queue_receive_blocking(mtx, &mut [], PORT_MAX_DELAY) {
        uart_puts(b"LOW_LOCK\n\0");
        let _ = queue_send_blocking(sem, &[], 0, false);
        uart_puts(b"LOW_UNLOCK\n\0");
        let _ = queue_send_blocking(mtx, &[], 0, false);
    }
    loop {
        // SAFETY: Delay is called from a running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe { board_init() };

    let sem = with_kernel(|k| k.create_binary_semaphore().expect("create binary sem"));
    let mtx = with_kernel(|k| k.create_mutex().expect("create mutex"));
    SEM_RAW.store(sem.to_raw_u32(), Ordering::Release);
    MTX_RAW.store(mtx.to_raw_u32(), Ordering::Release);

    if queue_send_blocking(sem, &[], 0, false) && queue_receive_blocking(sem, &mut [], 0) {
        uart_puts(b"SEM_OK\n\0");
    }

    // SAFETY: Task entry points and static names are valid for the lifetime of the scheduler.
    unsafe {
        let _ = xTaskCreate(
            Some(high_task),
            c"HIGH".as_ptr(),
            256,
            core::ptr::null_mut(),
            2 as UBaseType,
            core::ptr::null_mut(),
        );
        let _ = xTaskCreate(
            Some(low_task),
            c"LOW".as_ptr(),
            256,
            core::ptr::null_mut(),
            1 as UBaseType,
            core::ptr::null_mut(),
        );
        vTaskStartScheduler();
    }

    0
}
