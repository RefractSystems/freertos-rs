//! Pure-Rust `#![no_std]` FreeRTOS software timer demo.

#![no_std]

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{TimerHandle, vTaskStartScheduler, with_kernel};
use freertos_rs::kernel::GenHandle;

unsafe extern "C" {
    fn board_init();
    fn board_timer_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

static ONESHOT_RAW: AtomicU32 = AtomicU32::new(0);
static PERIODIC_RAW: AtomicU32 = AtomicU32::new(0);
static ONESHOT_COUNT: AtomicU32 = AtomicU32::new(0);
static PERIODIC_COUNT: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn oneshot_cb(_timer: TimerHandle) {
    let h = GenHandle::from_raw_u32(ONESHOT_RAW.load(Ordering::Acquire)).expect("oneshot handle");
    let count = ONESHOT_COUNT.load(Ordering::Acquire) + 1;
    ONESHOT_COUNT.store(count, Ordering::Release);
    if count == 1 {
        uart_puts(b"ONESHOT_1\n\0");
        let _ = with_kernel(|k| k.reset_timer(h));
    } else {
        uart_puts(b"ONESHOT_2\n\0");
        let _ = with_kernel(|k| k.delete_timer(h));
    }
}

unsafe extern "C" fn periodic_cb(_timer: TimerHandle) {
    let h = GenHandle::from_raw_u32(PERIODIC_RAW.load(Ordering::Acquire)).expect("periodic handle");
    let count = PERIODIC_COUNT.load(Ordering::Acquire) + 1;
    PERIODIC_COUNT.store(count, Ordering::Release);
    if count == 1 {
        uart_puts(b"PERIODIC_1\n\0");
    } else {
        uart_puts(b"PERIODIC_2\n\0");
        let _ = with_kernel(|k| k.stop_timer(h));
        uart_puts(b"TIMER_DONE\n\0");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe {
        board_init();
        board_timer_init();
    };

    let oneshot = with_kernel(|k| {
        k.create_timer(5, false, 1, oneshot_cb as *const c_void as usize)
            .expect("create oneshot")
    });
    let periodic = with_kernel(|k| {
        k.create_timer(7, true, 2, periodic_cb as *const c_void as usize)
            .expect("create periodic")
    });
    ONESHOT_RAW.store(oneshot.to_raw_u32(), Ordering::Release);
    PERIODIC_RAW.store(periodic.to_raw_u32(), Ordering::Release);

    with_kernel(|k| {
        k.start_timer(oneshot).expect("start oneshot");
        k.start_timer(periodic).expect("start periodic");
    });

    // SAFETY: Starts scheduler on initialized board.
    unsafe { vTaskStartScheduler() };
    0
}
