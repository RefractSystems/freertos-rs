//! Pure-Rust `#![no_std]` FreeRTOS heap & malloc-failed hook demo.

#![no_std]

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;

use freertos_rs::ffi::{
    pvPortMalloc, vPortFree, vTaskDelete, vTaskStartScheduler, with_kernel, xPortGetFreeHeapSize,
    xTaskCreate,
};
use freertos_rs::types::TaskHandle;

unsafe extern "C" {
    fn board_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn vApplicationMallocFailedHook() {
    uart_puts(b"MALLOC_FAILED_HOOK\n\0");
}

unsafe extern "C" fn heap_task(_arg: *mut c_void) {
    let before = xPortGetFreeHeapSize();
    let p1 = pvPortMalloc(128).cast::<u8>();
    let p2 = pvPortMalloc(256).cast::<u8>();
    if !p1.is_null() && !p2.is_null() {
        // SAFETY: `p1` and `p2` are valid non-null allocations of 128 and 256 bytes.
        unsafe {
            *p1 = 0xA5;
            *p2 = 0x5A;
            let during = xPortGetFreeHeapSize();
            if *p1 == 0xA5 && *p2 == 0x5A && during < before {
                uart_puts(b"HEAP_ALLOC_OK\n\0");
            }
        }
    }
    // SAFETY: `p1` and `p2` were allocated by `pvPortMalloc`.
    unsafe {
        vPortFree(p1.cast::<c_void>());
        vPortFree(p2.cast::<c_void>());
    }
    let after = xPortGetFreeHeapSize();
    if after == before {
        uart_puts(b"HEAP_FREE_OK\n\0");
    }
    let oom = pvPortMalloc(0x10_0000);
    if oom.is_null() {
        uart_puts(b"HEAP_OOM_NULL\n\0");
    }
    uart_puts(b"HEAP_DONE\n\0");
    // SAFETY: Deletes the currently running task.
    unsafe { vTaskDelete(TaskHandle(null_mut())) };
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe { board_init() };
    let _ = with_kernel(|_| ());

    // SAFETY: Static NUL-terminated name and valid task entry point.
    unsafe {
        xTaskCreate(
            Some(heap_task),
            b"HEAP\0".as_ptr().cast::<c_char>(),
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
