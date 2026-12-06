//! Pure-Rust `#![no_std]` FreeRTOS task/scheduler and critical-section demo (`T-16672`).

#![no_std]

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use freertos_rs::ffi::{
    vTaskDelay, vTaskDelayUntil, vTaskDelete, vTaskEnterCritical, vTaskExitCritical, vTaskResume,
    vTaskStartScheduler, vTaskSuspend, xTaskCreate, xTaskCreateStatic, xTaskGetTickCount,
};
use freertos_rs::types::{StackType, StaticTask, TaskHandle, TickType};

unsafe extern "C" {
    fn board_init();
    fn board_timer_init();
    fn board_uart_puts(s: *const c_char);
}

fn uart_puts(s: &[u8]) {
    // SAFETY: Caller passes NUL-terminated static byte strings.
    unsafe { board_uart_puts(s.as_ptr().cast::<c_char>()) };
}

const STATIC_TASK_STACK_WORDS: usize = 256;

#[repr(transparent)]
struct SyncStaticCell<T>(UnsafeCell<T>);

// SAFETY: Mutated only by FreeRTOS task creation before scheduler start.
unsafe impl<T> Sync for SyncStaticCell<T> {}

static STATIC_STACK: SyncStaticCell<[StackType; STATIC_TASK_STACK_WORDS]> =
    SyncStaticCell(UnsafeCell::new([0; STATIC_TASK_STACK_WORDS]));
static STATIC_TCB: SyncStaticCell<StaticTask> =
    SyncStaticCell(UnsafeCell::new(StaticTask { opaque: [0; 32] }));
static WORKER_HANDLE_RAW: AtomicU32 = AtomicU32::new(0);
static CRIT_COUNT: AtomicU32 = AtomicU32::new(0);
static WORKER_READY: AtomicU32 = AtomicU32::new(0);

extern "C" fn static_task(_arg: *mut c_void) {
    // SAFETY: Critical section balanced before exit.
    unsafe {
        vTaskEnterCritical();
        let next = CRIT_COUNT.load(Ordering::Relaxed) + 1;
        CRIT_COUNT.store(next, Ordering::Relaxed);
        vTaskExitCritical();
    }
    if CRIT_COUNT.load(Ordering::Acquire) == 1 {
        uart_puts(b"CRIT_OK\n\0");
    }
    uart_puts(b"STATIC_OK\n\0");
    // SAFETY: Deleting current task passes null handle.
    unsafe { vTaskDelete(TaskHandle(null_mut())) };
}

extern "C" fn worker_task(_arg: *mut c_void) {
    WORKER_READY.store(1, Ordering::Release);
    // SAFETY: Called from a running FreeRTOS task.
    unsafe { vTaskDelay(1) };
    uart_puts(b"WORKER_RESUMED\n\0");
    // SAFETY: Called from a running FreeRTOS task with valid TickType pointer.
    let mut last_wake: TickType = unsafe { xTaskGetTickCount() };
    // SAFETY: `last_wake` is valid and aligned on the task stack.
    unsafe { vTaskDelayUntil(&raw mut last_wake, 2) };
    uart_puts(b"WORKER_DELAY_UNTIL\n\0");
    // SAFETY: Called from a running FreeRTOS task.
    if unsafe { xTaskGetTickCount() } > 0 {
        uart_puts(b"TICK_OK\n\0");
    }
    uart_puts(b"WORKER_DELETE\n\0");
    // SAFETY: Deleting current task passes null handle.
    unsafe { vTaskDelete(TaskHandle(null_mut())) };
}

extern "C" fn ctrl_task(_arg: *mut c_void) {
    while WORKER_READY.load(Ordering::Acquire) == 0 {
        // SAFETY: Called from a running FreeRTOS task.
        unsafe { vTaskDelay(1) };
    }
    let worker = TaskHandle(WORKER_HANDLE_RAW.load(Ordering::Acquire) as *mut c_void);
    uart_puts(b"CTRL_SUSPEND_WORKER\n\0");
    // SAFETY: `worker` was initialized by `xTaskCreate` before scheduler start.
    unsafe {
        vTaskSuspend(worker);
        vTaskDelay(3);
    }
    uart_puts(b"CTRL_RESUME_WORKER\n\0");
    // SAFETY: `worker` is a valid suspended task handle.
    unsafe {
        vTaskResume(worker);
        vTaskDelay(5);
    }
    uart_puts(b"TASK_DONE\n\0");
    loop {
        // SAFETY: Called from a running FreeRTOS task.
        unsafe { vTaskDelay(100) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: Hardware init runs once before scheduler startup.
    unsafe {
        board_init();
        board_timer_init();
    }

    let mut worker_handle = TaskHandle(null_mut());
    // SAFETY: Static buffers, entry points, and task names outlive the scheduler.
    unsafe {
        let _ = xTaskCreateStatic(
            Some(static_task),
            c"STAT".as_ptr(),
            STATIC_TASK_STACK_WORDS as u32,
            null_mut(),
            3,
            STATIC_STACK.0.get().cast::<StackType>(),
            STATIC_TCB.0.get(),
        );
        let _ = xTaskCreate(
            Some(worker_task),
            c"WORK".as_ptr(),
            256,
            null_mut(),
            2,
            &raw mut worker_handle,
        );
        WORKER_HANDLE_RAW.store(worker_handle.0 as usize as u32, Ordering::Release);
        let _ = xTaskCreate(
            Some(ctrl_task),
            c"CTRL".as_ptr(),
            256,
            null_mut(),
            1,
            null_mut(),
        );
        vTaskStartScheduler();
    }

    0
}
