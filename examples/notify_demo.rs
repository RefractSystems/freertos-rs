//! Pure-Rust `#![no_std]` FreeRTOS task-notifications demo.

#![no_std]

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    ulTaskGenericNotifyTake, vTaskDelete, vTaskStartScheduler, with_kernel, xTaskCreate,
    xTaskGenericNotify, xTaskNotifyWait,
};
use freertos_rs::types::{PD_TRUE, PORT_MAX_DELAY, TaskHandle};

unsafe extern "C" {
    fn board_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

static WAITER_RAW: AtomicU32 = AtomicU32::new(0);

fn waiter_handle() -> TaskHandle {
    TaskHandle(WAITER_RAW.load(Ordering::Acquire) as usize as *mut c_void)
}

unsafe extern "C" fn waiter_task(_arg: *mut c_void) {
    let mut value = 0u32;
    uart_puts(b"NOTIFY_WAIT_START\n\0");
    // SAFETY: `value` is writable and stack-allocated for the duration of the call.
    let ok = unsafe { xTaskNotifyWait(0, 0xFF, &mut value, PORT_MAX_DELAY) };
    if ok == PD_TRUE && value == 0x05 {
        uart_puts(b"NOTIFY_WAIT_GOT\n\0");
    }
    let count = ulTaskGenericNotifyTake(0, PD_TRUE, PORT_MAX_DELAY);
    if count >= 1 {
        uart_puts(b"NOTIFY_TAKE_OK\n\0");
    }
    uart_puts(b"NOTIFY_DONE\n\0");
    // SAFETY: Deletes the currently running task.
    unsafe { vTaskDelete(TaskHandle(null_mut())) };
}

unsafe extern "C" fn notifier_task(_arg: *mut c_void) {
    let waiter = waiter_handle();
    uart_puts(b"NOTIFY_SEND_BITS\n\0");
    // SAFETY: `waiter` was initialized before scheduler startup.
    unsafe {
        let _ = xTaskGenericNotify(waiter, 0, 0x05, 1, null_mut());
        uart_puts(b"NOTIFY_GIVE\n\0");
        let _ = xTaskGenericNotify(waiter, 0, 0, 2, null_mut());
        vTaskDelete(TaskHandle(null_mut()));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe { board_init() };
    let _ = with_kernel(|_| ());

    let mut waiter = TaskHandle(null_mut());
    // SAFETY: Static NUL-terminated names and valid task entry points.
    unsafe {
        xTaskCreate(
            Some(waiter_task),
            b"WAIT\0".as_ptr().cast::<c_char>(),
            512,
            null_mut(),
            2,
            &mut waiter,
        );
        WAITER_RAW.store(waiter.0 as usize as u32, Ordering::Release);
        xTaskCreate(
            Some(notifier_task),
            b"NTFY\0".as_ptr().cast::<c_char>(),
            512,
            null_mut(),
            1,
            null_mut(),
        );
        vTaskStartScheduler();
    }

    loop {
        core::hint::spin_loop();
    }
}
