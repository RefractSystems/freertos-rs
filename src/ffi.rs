//! 1:1 `FreeRTOS` C-ABI entry points (`#[unsafe(no_mangle)] pub extern "C"`).
//!
//! Each symbol preserves upstream `FreeRTOS` V11.1.0 signatures so unmodified C
//! applications and vendor HALs link directly against `libfreertos_rs.a`.

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;

use crate::heap::{KernelHeap, HEAP_U64_WORDS};
use crate::kernel::{GenHandle, KernelState};
use crate::port;
use crate::queue::QueueKind;
use crate::sync::KernelLock;
use crate::types::{
    BaseType, QueueHandle, StackType, StaticQueue, StaticTask, TaskFunction, TaskHandle, TickType,
    UBaseType, PD_FALSE, PD_TRUE,
};

static KERNEL: KernelLock<KernelState> = KernelLock::new(KernelState::new());
static HEAP_META: KernelLock<KernelHeap> = KernelLock::new(KernelHeap::new());
static HEAP_MEM: KernelLock<[u64; HEAP_U64_WORDS]> = KernelLock::new([0; HEAP_U64_WORDS]);

fn gen_to_task_handle(handle: GenHandle) -> TaskHandle {
    TaskHandle(usize::try_from(handle.to_raw_u32()).map_or(null_mut(), |v| v as *mut c_void))
}

fn task_handle_to_gen(handle: TaskHandle) -> Option<GenHandle> {
    let raw = u32::try_from(handle.0 as usize).ok()?;
    GenHandle::from_raw_u32(raw).ok()
}

unsafe fn cstr_bytes(pc_name: *const c_char) -> [u8; 16] {
    let mut buf = [0u8; 16];
    if pc_name.is_null() {
        return buf;
    }
    for (i, slot) in buf.iter_mut().enumerate() {
        // SAFETY: Caller guarantees `pc_name` is a valid NUL-terminated C string.
        let ptr = unsafe { pc_name.add(i) };
        // SAFETY: `ptr` points within the NUL-terminated `pc_name` string.
        let ch = unsafe { *ptr };
        if ch == 0 {
            break;
        }
        *slot = ch.to_ne_bytes()[0];
    }
    buf
}

unsafe extern "C" {
    fn vApplicationStackOverflowHook(x_task: TaskHandle, pc_task_name: *const c_char);
}

struct TaskStackSpec {
    base: usize,
    top: usize,
    words: usize,
    heap_offset: Option<usize>,
}

fn register_task_with_stack(
    name: &[u8; 16],
    prio: u8,
    entry_fn: usize,
    pv_parameters: usize,
    stack: &TaskStackSpec,
) -> Result<GenHandle, ()> {
    if stack.base != 0 && stack.words != 0 {
        // SAFETY: `stack.base` points to the bottom of the task's writable stack buffer.
        unsafe { core::ptr::write_volatile(stack.base as *mut u32, crate::kernel::STACK_CANARY) };
    }
    let aligned_top = stack.top & !0x7;
    let initial_sp = port::init_task_stack(aligned_top, entry_fn, pv_parameters);
    let mut k = KERNEL.lock();
    let handle = k
        .create_task(name, prio, entry_fn, pv_parameters, stack.base, stack.words)
        .map_err(|_| ())?;
    k.set_task_stack(handle, initial_sp, stack.heap_offset);
    Ok(handle)
}

/// Creates a new `FreeRTOS` task in the static kernel arena.
///
/// # Safety
/// Caller must pass valid `pc_name` C-string, `px_task_code` entry point, and
/// writable `px_created_task` pointer (or null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskCreate(
    px_task_code: TaskFunction,
    pc_name: *const c_char,
    us_stack_depth: u16,
    pv_parameters: *mut c_void,
    ux_priority: UBaseType,
    px_created_task: *mut TaskHandle,
) -> BaseType {
    let Some(entry_fn) = px_task_code else {
        return PD_FALSE;
    };
    let Ok(prio) = u8::try_from(ux_priority) else {
        return PD_FALSE;
    };
    // SAFETY: Caller guarantees `pc_name` is null or a valid C string.
    let name = unsafe { cstr_bytes(pc_name) };
    let stack_words = usize::from(us_stack_depth);
    let Some((offset_u64, len_u64)) = HEAP_META.lock().alloc_u32_words(stack_words) else {
        return PD_FALSE;
    };
    let stack_base = {
        let mut mem = HEAP_MEM.lock();
        let Some(slice) = mem.get_mut(offset_u64) else {
            drop(mem);
            HEAP_META.lock().free(offset_u64);
            return PD_FALSE;
        };
        core::ptr::from_mut(slice) as usize
    };
    let stack_top = stack_base.saturating_add(len_u64.saturating_mul(8));
    let Ok(handle) = register_task_with_stack(
        &name,
        prio,
        entry_fn as usize,
        pv_parameters as usize,
        &TaskStackSpec {
            base: stack_base,
            top: stack_top,
            words: stack_words,
            heap_offset: Some(offset_u64),
        },
    ) else {
        HEAP_META.lock().free(offset_u64);
        return PD_FALSE;
    };
    if !px_created_task.is_null() {
        // SAFETY: Caller guarantees `px_created_task` is valid and writable.
        unsafe { *px_created_task = gen_to_task_handle(handle) };
    }
    PD_TRUE
}

/// Creates a new `FreeRTOS` task using caller-provided static storage.
///
/// # Safety
/// Caller must pass valid `pc_name` C-string and non-null, properly aligned
/// `pux_stack_buffer` and `px_task_buffer` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskCreateStatic(
    px_task_code: TaskFunction,
    pc_name: *const c_char,
    ul_stack_depth: u32,
    pv_parameters: *mut c_void,
    ux_priority: UBaseType,
    pux_stack_buffer: *mut StackType,
    px_task_buffer: *mut StaticTask,
) -> TaskHandle {
    let Some(entry_fn) = px_task_code else {
        return TaskHandle(null_mut());
    };
    if pux_stack_buffer.is_null() || px_task_buffer.is_null() {
        return TaskHandle(null_mut());
    }
    let Ok(prio) = u8::try_from(ux_priority) else {
        return TaskHandle(null_mut());
    };
    // SAFETY: Caller guarantees `pc_name` is null or a valid C string.
    let name = unsafe { cstr_bytes(pc_name) };
    let stack_base = pux_stack_buffer as usize;
    let stack_words = ul_stack_depth as usize;
    let stack_top = stack_base.saturating_add(stack_words.saturating_mul(4));
    match register_task_with_stack(
        &name,
        prio,
        entry_fn as usize,
        pv_parameters as usize,
        &TaskStackSpec {
            base: stack_base,
            top: stack_top,
            words: stack_words,
            heap_offset: None,
        },
    ) {
        Ok(handle) => gen_to_task_handle(handle),
        Err(()) => TaskHandle(null_mut()),
    }
}

/// Deletes a `FreeRTOS` task and invalidates its generational handle.
///
/// # Safety
/// `x_task_to_delete` must be null (self) or a valid `TaskHandle`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskDelete(x_task_to_delete: TaskHandle) {
    let target = if x_task_to_delete.0.is_null() {
        None
    } else {
        let Some(h) = task_handle_to_gen(x_task_to_delete) else {
            return;
        };
        Some(h)
    };
    let is_self = target.is_none();
    let heap_off = {
        let mut k = KERNEL.lock();
        let off = k.task_heap_offset(target);
        if is_self {
            port::set_current_sp_ptr(null_mut());
        }
        let _handled: bool = k.delete_task(target).is_ok();
        off
    };
    if let Some(off) = heap_off {
        HEAP_META.lock().free(off);
    }
    if is_self {
        port::yield_port();
    }
}

unsafe extern "C" fn idle_task_entry(_arg: *mut c_void) {
    loop {
        #[cfg(any(target_arch = "arm", target_arch = "riscv32"))]
        // SAFETY: Idle task halts until the next interrupt.
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
        #[cfg(not(any(target_arch = "arm", target_arch = "riscv32")))]
        core::hint::spin_loop();
    }
}

/// Starts the `FreeRTOS` preemptive scheduler.
///
/// # Safety
/// Must be called from privileged thread mode before interrupts are enabled for
/// task switching.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskStartScheduler() {
    // SAFETY: Creates the idle task at priority 0 so `select_next_task` always
    // has a ready task when all application tasks are blocked.
    let _idle_created = unsafe {
        xTaskCreate(
            Some(idle_task_entry),
            c"IDLE".as_ptr(),
            512,
            null_mut(),
            0,
            null_mut(),
        )
    };
    let first_sp_ptr = {
        let mut k = KERNEL.lock();
        if k.start_scheduler().is_err() {
            return;
        }
        k.current_stack_ptr_mut().unwrap_or(null_mut())
    };
    if !first_sp_ptr.is_null() {
        port::start_scheduler_port(first_sp_ptr);
    }
}

fn check_stack_canary(stack_base: usize) -> bool {
    if stack_base == 0 {
        true
    } else {
        // SAFETY: `stack_base` is the 4-byte-aligned start of the task's stack buffer.
        unsafe { core::ptr::read_volatile(stack_base as *const u32) == crate::kernel::STACK_CANARY }
    }
}

/// Checks stack bounds and canary for `current_psp` BEFORE `PendSV_Handler` pushes context.
///
/// Releases `KERNEL` lock before invoking `vApplicationStackOverflowHook` and halting.
///
/// # Safety
/// Must only be called from `PendSV_Handler` before saving task registers onto `current_psp`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vPortCheckStackBeforeSwitch(current_psp: usize, sp_ptr: usize) {
    let info = {
        let k = KERNEL.lock();
        k.stack_guard_info_for_sp_ptr(sp_ptr, current_psp)
    };
    if let Some((handle, _, _)) =
        info.filter(|&(_, stack_base, bounds_ok)| !bounds_ok || !check_stack_canary(stack_base))
    {
        // SAFETY: `KERNEL` lock is already dropped; hook is weak-linked or user-supplied.
        unsafe { vApplicationStackOverflowHook(gen_to_task_handle(handle), null_mut()) };
        loop {
            core::hint::spin_loop();
        }
    }
}

/// Switches to the next highest-priority ready task (called by `PendSV_Handler`).
///
/// # Safety
/// Must only be called from `PendSV_Handler` with `BASEPRI` masked.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskSwitchContext() {
    let mut k = KERNEL.lock();
    let guard = k.current_stack_check_info();
    if guard.is_some_and(|(stack_base, bounds_ok)| !bounds_ok || !check_stack_canary(stack_base)) {
        drop(k);
        loop {
            core::hint::spin_loop();
        }
    }
    let _next = k.select_next_task();
    let sp_ptr = k.current_stack_ptr_mut().unwrap_or(null_mut());
    drop(k);
    port::set_current_sp_ptr(sp_ptr);
}

/// Advances the `FreeRTOS` tick counter (called by `SysTick_Handler`).
///
/// Returns `pdTRUE` if a context switch should be pended.
///
/// # Safety
/// Must only be called from `SysTick_Handler` with `BASEPRI` masked.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskIncrementTick() -> BaseType {
    BaseType::from(KERNEL.lock().advance_tick())
}

/// Delays the calling task for at least `x_ticks_to_delay` ticks.
///
/// # Safety
/// Must only be called from a running task context, never from an ISR.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskDelay(x_ticks_to_delay: TickType) {
    if KERNEL.lock().delay_current(x_ticks_to_delay).is_ok() {
        port::yield_port();
    }
}

/// Delays the calling task until an absolute wake tick.
///
/// # Safety
/// `px_previous_wake_time` must be a valid, non-null pointer to a `TickType`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskDelayUntil(
    px_previous_wake_time: *mut TickType,
    x_time_increment: TickType,
) {
    if px_previous_wake_time.is_null() {
        return;
    }
    let mut k = KERNEL.lock();
    // SAFETY: Caller guarantees `px_previous_wake_time` is valid and writable.
    let prev = unsafe { *px_previous_wake_time };
    let next_wake = prev.wrapping_add(x_time_increment);
    // SAFETY: Caller guarantees `px_previous_wake_time` is valid and writable.
    unsafe { *px_previous_wake_time = next_wake };
    let delta = next_wake.wrapping_sub(k.tick_count());
    let delayed = k.delay_current(delta).is_ok();
    drop(k);
    if delayed {
        port::yield_port();
    }
}

/// Returns the current `FreeRTOS` tick count.
///
/// # Safety
/// Safe to call from task context once the scheduler is initialized.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskGetTickCount() -> TickType {
    KERNEL.lock().tick_count()
}

/// Suspends a `FreeRTOS` task.
///
/// # Safety
/// `x_task_to_suspend` must be null (self) or a valid `TaskHandle`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskSuspend(x_task_to_suspend: TaskHandle) {
    let target = if x_task_to_suspend.0.is_null() {
        None
    } else {
        let Some(h) = task_handle_to_gen(x_task_to_suspend) else {
            return;
        };
        Some(h)
    };
    let _suspended: bool = KERNEL.lock().suspend_task(target).is_ok();
}

/// Resumes a suspended `FreeRTOS` task.
///
/// # Safety
/// `x_task_to_resume` must be a valid `TaskHandle`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskResume(x_task_to_resume: TaskHandle) {
    if let Some(h) = task_handle_to_gen(x_task_to_resume) {
        let _resumed: bool = KERNEL.lock().resume_task(h).is_ok();
    }
}

/// Enters a `FreeRTOS` critical section.
///
/// # Safety
/// Must be paired with `vTaskExitCritical` on the same execution context.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskEnterCritical() {
    port::enter_critical_port();
    KERNEL.lock().enter_critical();
}

/// Exits a `FreeRTOS` critical section.
///
/// # Safety
/// Must be paired with a prior `vTaskEnterCritical` call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskExitCritical() {
    KERNEL.lock().exit_critical();
    port::exit_critical_port();
}

fn gen_to_queue_handle(handle: GenHandle) -> QueueHandle {
    QueueHandle(usize::try_from(handle.to_raw_u32()).map_or(null_mut(), |v| v as *mut c_void))
}

fn queue_handle_to_gen(handle: QueueHandle) -> Option<GenHandle> {
    let raw = u32::try_from(handle.0 as usize).ok()?;
    GenHandle::from_raw_u32(raw).ok()
}

/// Creates a `FreeRTOS` queue dynamically.
///
/// # Safety
/// Caller must ensure `ux_queue_length * ux_item_size` fits in available memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueGenericCreate(
    ux_queue_length: UBaseType,
    ux_item_size: UBaseType,
    uc_queue_type: u8,
) -> QueueHandle {
    let Some(kind) = QueueKind::from_c_type(uc_queue_type) else {
        return QueueHandle(null_mut());
    };
    let Ok(cap) = usize::try_from(ux_queue_length) else {
        return QueueHandle(null_mut());
    };
    let Ok(item_size) = usize::try_from(ux_item_size) else {
        return QueueHandle(null_mut());
    };
    match KERNEL.lock().create_queue_with_kind(cap, item_size, kind) {
        Ok(h) => gen_to_queue_handle(h),
        Err(_) => QueueHandle(null_mut()),
    }
}

/// Creates a `FreeRTOS` queue using caller-provided static storage.
///
/// # Safety
/// `puc_queue_storage` (when `ux_item_size > 0`) and `px_static_queue` must be
/// valid, non-null pointers for the queue's lifetime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueGenericCreateStatic(
    ux_queue_length: UBaseType,
    ux_item_size: UBaseType,
    puc_queue_storage: *mut u8,
    px_static_queue: *mut StaticQueue,
    uc_queue_type: u8,
) -> QueueHandle {
    if px_static_queue.is_null() || (ux_item_size > 0 && puc_queue_storage.is_null()) {
        return QueueHandle(null_mut());
    }
    // SAFETY: Validated non-null pointers above; delegate to arena creator.
    unsafe { xQueueGenericCreate(ux_queue_length, ux_item_size, uc_queue_type) }
}

/// Sends an item to a `FreeRTOS` queue from task context.
///
/// # Safety
/// `x_queue` must be a valid `QueueHandle` and `pv_item_to_queue` must point to
/// `ux_item_size` readable bytes (or be null when item size is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueGenericSend(
    x_queue: QueueHandle,
    pv_item_to_queue: *const c_void,
    x_ticks_to_wait: TickType,
    x_copy_position: BaseType,
) -> BaseType {
    let Some(h) = queue_handle_to_gen(x_queue) else {
        return PD_FALSE;
    };
    let mut k = KERNEL.lock();
    let Some(item_size) = k.queue_item_size(h) else {
        return PD_FALSE;
    };
    let slice = if item_size == 0 {
        &[]
    } else if pv_item_to_queue.is_null() {
        return PD_FALSE;
    } else {
        // SAFETY: Caller guarantees `pv_item_to_queue` is readable for `item_size` bytes.
        unsafe { core::slice::from_raw_parts(pv_item_to_queue.cast::<u8>(), item_size) }
    };
    let send_to_front = x_copy_position == 1;
    loop {
        let prev_slot = k.current_task_slot();
        match k.queue_send(h, slice, x_ticks_to_wait, send_to_front) {
            Ok(crate::queue::QueueOutcome::Completed) => {
                let preempt = k.current_task_slot() != prev_slot;
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return PD_TRUE;
            }
            Ok(crate::queue::QueueOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return PD_FALSE;
            }
        }
    }
}

/// Sends an item to a `FreeRTOS` queue from ISR context.
///
/// # Safety
/// `x_queue` must be valid, `pv_item_to_queue` must be readable for `ux_item_size`
/// bytes, and `px_higher_priority_task_woken` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueGenericSendFromISR(
    x_queue: QueueHandle,
    pv_item_to_queue: *const c_void,
    px_higher_priority_task_woken: *mut BaseType,
    x_copy_position: BaseType,
) -> BaseType {
    let Some(h) = queue_handle_to_gen(x_queue) else {
        return PD_FALSE;
    };
    let mut k = KERNEL.lock();
    let Some(item_size) = k.queue_item_size(h) else {
        return PD_FALSE;
    };
    let slice = if item_size == 0 {
        &[]
    } else if pv_item_to_queue.is_null() {
        return PD_FALSE;
    } else {
        // SAFETY: Caller guarantees `pv_item_to_queue` is readable for `item_size` bytes.
        unsafe { core::slice::from_raw_parts(pv_item_to_queue.cast::<u8>(), item_size) }
    };
    let send_to_front = x_copy_position == 1;
    match k.queue_send_from_isr(h, slice, send_to_front) {
        Ok(woken) => {
            if woken && !px_higher_priority_task_woken.is_null() {
                // SAFETY: Caller guarantees `px_higher_priority_task_woken` is writable.
                unsafe { *px_higher_priority_task_woken = PD_TRUE };
            }
            PD_TRUE
        }
        Err(_) => PD_FALSE,
    }
}

/// Receives an item from a `FreeRTOS` queue in task context.
///
/// # Safety
/// `x_queue` must be a valid `QueueHandle` and `pv_buffer` must point to
/// `ux_item_size` writable bytes (or be null when item size is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueReceive(
    x_queue: QueueHandle,
    pv_buffer: *mut c_void,
    x_ticks_to_wait: TickType,
) -> BaseType {
    let Some(h) = queue_handle_to_gen(x_queue) else {
        return PD_FALSE;
    };
    let mut k = KERNEL.lock();
    let Some(item_size) = k.queue_item_size(h) else {
        return PD_FALSE;
    };
    let buf = if item_size == 0 {
        &mut []
    } else if pv_buffer.is_null() {
        return PD_FALSE;
    } else {
        // SAFETY: Caller guarantees `pv_buffer` is writable for `item_size` bytes.
        unsafe { core::slice::from_raw_parts_mut(pv_buffer.cast::<u8>(), item_size) }
    };
    let is_mutex = k.queue_kind(h) == Some(crate::queue::QueueKind::Mutex);
    loop {
        let prev_slot = k.current_task_slot();
        match k.queue_receive(h, buf, x_ticks_to_wait) {
            Ok(crate::queue::QueueOutcome::Completed) => {
                let preempt = k.current_task_slot() != prev_slot;
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return PD_TRUE;
            }
            Ok(crate::queue::QueueOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                if is_mutex {
                    // `give_mutex_for_slot` transfers ownership directly to the woken waiter.
                    return PD_TRUE;
                }
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return PD_FALSE;
            }
        }
    }
}

/// Receives an item from a `FreeRTOS` queue in ISR context.
///
/// # Safety
/// `x_queue` must be valid, `pv_buffer` must be writable for `ux_item_size`
/// bytes, and `px_higher_priority_task_woken` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueReceiveFromISR(
    x_queue: QueueHandle,
    pv_buffer: *mut c_void,
    px_higher_priority_task_woken: *mut BaseType,
) -> BaseType {
    let Some(h) = queue_handle_to_gen(x_queue) else {
        return PD_FALSE;
    };
    let mut k = KERNEL.lock();
    let Some(item_size) = k.queue_item_size(h) else {
        return PD_FALSE;
    };
    let buf = if item_size == 0 {
        &mut []
    } else if pv_buffer.is_null() {
        return PD_FALSE;
    } else {
        // SAFETY: Caller guarantees `pv_buffer` is writable for `item_size` bytes.
        unsafe { core::slice::from_raw_parts_mut(pv_buffer.cast::<u8>(), item_size) }
    };
    match k.queue_receive_from_isr(h, buf) {
        Ok(woken) => {
            if woken && !px_higher_priority_task_woken.is_null() {
                // SAFETY: Caller guarantees `px_higher_priority_task_woken` is writable.
                unsafe { *px_higher_priority_task_woken = PD_TRUE };
            }
            PD_TRUE
        }
        Err(_) => PD_FALSE,
    }
}

/// Creates a `FreeRTOS` priority-inheritance mutex.
///
/// # Safety
/// Caller must pass a valid `FreeRTOS` mutex queue-type constant.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueCreateMutex(uc_queue_type: u8) -> QueueHandle {
    // SAFETY: `xQueueGenericCreate` validates `uc_queue_type`.
    unsafe { xQueueGenericCreate(1, 0, uc_queue_type) }
}

/// Takes a `FreeRTOS` semaphore or mutex.
///
/// # Safety
/// `x_queue` must be a valid `SemaphoreHandle` created by `xQueueCreateMutex` or
/// `xQueueGenericCreate`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xQueueSemaphoreTake(
    x_queue: QueueHandle,
    x_ticks_to_wait: TickType,
) -> BaseType {
    // SAFETY: Zero-size receive takes a semaphore or mutex.
    unsafe { xQueueReceive(x_queue, null_mut(), x_ticks_to_wait) }
}
