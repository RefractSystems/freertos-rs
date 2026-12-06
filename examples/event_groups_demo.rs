//! Pure-Rust `#![no_std]` FreeRTOS event-groups demo.

#![no_std]

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    vTaskDelete, vTaskStartScheduler, with_kernel, xEventGroupClearBits, xEventGroupCreate,
    xEventGroupSetBits, xEventGroupSync, xEventGroupWaitBits, xTaskCreate,
};
use freertos_rs::types::{EventBits, EventGroupHandle, PD_TRUE, PORT_MAX_DELAY};

unsafe extern "C" {
    fn board_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

const BIT_0: EventBits = 1 << 0;
const BIT_1: EventBits = 1 << 1;
const BIT_2: EventBits = 1 << 2;
const BIT_3: EventBits = 1 << 3;
const BIT_SYNC_A: EventBits = 1 << 4;
const BIT_SYNC_B: EventBits = 1 << 5;

static EG_RAW: AtomicU32 = AtomicU32::new(0);

fn eg_handle() -> EventGroupHandle {
    EventGroupHandle(EG_RAW.load(Ordering::Acquire) as usize as *mut c_void)
}

unsafe extern "C" fn waiter_task(_arg: *mut c_void) {
    let eg = eg_handle();
    uart_puts(b"EG_WAIT\n\0");
    // SAFETY: `eg` was initialized before scheduler startup.
    let got = unsafe { xEventGroupWaitBits(eg, BIT_0 | BIT_1, PD_TRUE, PD_TRUE, PORT_MAX_DELAY) };
    if (got & (BIT_0 | BIT_1)) == (BIT_0 | BIT_1) {
        uart_puts(b"EG_GOT_ALL\n\0");
    }
    // SAFETY: `eg` is valid.
    unsafe {
        let _ = xEventGroupSetBits(eg, BIT_2 | BIT_3);
        let prev = xEventGroupClearBits(eg, BIT_3);
        if (prev & BIT_3) != 0 {
            uart_puts(b"EG_CLEARED\n\0");
        }
        let _ = xEventGroupSync(eg, BIT_SYNC_A, BIT_SYNC_A | BIT_SYNC_B, PORT_MAX_DELAY);
    }
    uart_puts(b"EG_SYNC_A\n\0");
    uart_puts(b"EG_DONE\n\0");
    // SAFETY: Deletes the currently running task.
    unsafe {
        vTaskDelete(core::mem::transmute::<
            *mut c_void,
            freertos_rs::types::TaskHandle,
        >(null_mut()))
    };
}

unsafe extern "C" fn setter_task(_arg: *mut c_void) {
    let eg = eg_handle();
    uart_puts(b"EG_SET_0\n\0");
    // SAFETY: `eg` is valid.
    unsafe {
        let _ = xEventGroupSetBits(eg, BIT_0);
        uart_puts(b"EG_SET_1\n\0");
        let _ = xEventGroupSetBits(eg, BIT_1);
        uart_puts(b"EG_SYNC_B_ENTER\n\0");
        let _ = xEventGroupSync(eg, BIT_SYNC_B, BIT_SYNC_A | BIT_SYNC_B, PORT_MAX_DELAY);
        vTaskDelete(core::mem::transmute::<
            *mut c_void,
            freertos_rs::types::TaskHandle,
        >(null_mut()));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe { board_init() };

    let eg = xEventGroupCreate();
    EG_RAW.store(eg.0 as usize as u32, Ordering::Release);
    let _ = with_kernel(|_| ());

    // SAFETY: Static NUL-terminated names and valid task entry points.
    unsafe {
        xTaskCreate(
            Some(waiter_task),
            b"WAIT\0".as_ptr().cast::<c_char>(),
            512,
            null_mut(),
            2,
            null_mut(),
        );
        xTaskCreate(
            Some(setter_task),
            b"SET\0".as_ptr().cast::<c_char>(),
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
