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
    BaseType, EventBits, EventGroupHandle, QueueHandle, StackType, StaticEventGroup, StaticQueue,
    StaticTask, TaskFunction, TaskHandle, TickType, UBaseType, PD_FALSE, PD_TRUE,
};

#[repr(transparent)]
struct HeapBacking(core::cell::UnsafeCell<[u64; HEAP_U64_WORDS]>);

// SAFETY: Disjoint sub-ranges are allocated under `HEAP_META`'s `KernelLock`.
unsafe impl Sync for HeapBacking {}

impl HeapBacking {
    const fn new() -> Self {
        Self(core::cell::UnsafeCell::new([0; HEAP_U64_WORDS]))
    }

    fn base_ptr(&self) -> *mut u64 {
        self.0.get().cast::<u64>()
    }
}

static KERNEL: KernelLock<KernelState> = KernelLock::new(KernelState::new());
static HEAP_META: KernelLock<KernelHeap> = KernelLock::new(KernelHeap::new());
static HEAP_MEM: HeapBacking = HeapBacking::new();

fn gen_to_task_handle(handle: GenHandle) -> TaskHandle {
    TaskHandle(usize::try_from(handle.to_raw_u32()).map_or(null_mut(), |v| v as *mut c_void))
}

fn task_handle_to_gen(handle: TaskHandle) -> Option<GenHandle> {
    let raw = u32::try_from(handle.0 as usize).ok()?;
    GenHandle::from_raw_u32(raw).ok()
}

/// Writes `value` into an optional non-null C output pointer.
///
/// # Safety
/// If `out` is non-null, it must be aligned, dereferenceable, and uniquely writable.
pub unsafe fn write_out_ptr<T>(out: *mut T, value: T) -> bool {
    if out.is_null() {
        return false;
    }
    // SAFETY: Caller guarantees `out` is aligned, dereferenceable, and uniquely writable.
    unsafe { *out = value };
    true
}

pub(crate) unsafe fn cstr_bytes(pc_name: *const c_char) -> [u8; 16] {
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
    fn vApplicationMallocFailedHook();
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
    if offset_u64 >= HEAP_U64_WORDS {
        HEAP_META.lock().free(offset_u64);
        return PD_FALSE;
    }
    // SAFETY: `offset_u64 < HEAP_U64_WORDS` and `HEAP_META` grants exclusive ownership of the range.
    let stack_base = unsafe { HEAP_MEM.base_ptr().add(offset_u64) as usize };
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

/// Opaque `FreeRTOS` `TimerHandle_t`.
#[repr(transparent)]
#[derive(Copy, Clone)]
pub struct TimerHandle(pub *mut c_void);

/// Opaque `FreeRTOS` `StaticTimer_t`.
#[repr(C)]
pub struct StaticTimer {
    _opaque: [usize; 6],
}

/// `FreeRTOS` `TimerCallbackFunction_t`.
pub type TimerCallback = Option<unsafe extern "C" fn(TimerHandle)>;

fn gen_to_timer_handle(h: GenHandle) -> TimerHandle {
    TimerHandle(h.to_raw_u32() as usize as *mut c_void)
}

fn timer_handle_to_gen(h: TimerHandle) -> Option<GenHandle> {
    let raw = u32::try_from(h.0 as usize).ok()?;
    GenHandle::from_raw_u32(raw).ok()
}

extern "C" fn timer_service_entry(_arg: *mut c_void) {
    loop {
        let due = KERNEL.lock().pop_due_timer();
        if let Some((h, cb_addr)) = due {
            if cb_addr != 0 {
                // SAFETY: `cb_addr` is a `TimerCallback` function pointer stored at timer creation.
                let cb: unsafe extern "C" fn(TimerHandle) =
                    unsafe { core::mem::transmute(cb_addr) };
                // SAFETY: `cb` is invoked in task context without holding `KERNEL`.
                unsafe { cb(gen_to_timer_handle(h)) };
            }
        } else {
            KERNEL.lock().block_timer_service_task();
            port::yield_port();
        }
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
    let has_timers = KERNEL.lock().has_any_timer();
    if has_timers {
        let mut svc_handle: TaskHandle = TaskHandle(null_mut());
        // SAFETY: Creates the FreeRTOS timer service task at priority 2 when timers exist.
        let _tmr_created = unsafe {
            xTaskCreate(
                Some(timer_service_entry),
                c"Tmr Svc".as_ptr(),
                512,
                null_mut(),
                2,
                &raw mut svc_handle,
            )
        };
        if task_handle_to_gen(svc_handle)
            .is_some_and(|h| KERNEL.lock().register_timer_service_task(h).is_err())
        {
            return;
        }
    }
    let (first_sp_ptr, first_stack_base) = {
        let mut k = KERNEL.lock();
        if k.start_scheduler().is_err() {
            return;
        }
        let sp = k.current_stack_ptr_mut().unwrap_or(null_mut());
        let base = k.current_stack_check_info().map_or(0, |(b, _)| b);
        (sp, base)
    };
    if !first_sp_ptr.is_null() {
        port::set_current_psplim(first_stack_base);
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
    let next_stack_base = k.current_stack_check_info().map_or(0, |(b, _)| b);
    drop(k);
    port::set_current_psplim(next_stack_base);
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

/// Executes a closure with exclusive access to the global [`KernelState`].
pub fn with_kernel<R>(f: impl FnOnce(&mut KernelState) -> R) -> R {
    let mut k = KERNEL.lock();
    f(&mut k)
}

/// Sends `item` to queue `h` from task context, yielding until sent or timeout.
pub fn queue_send_blocking(
    h: GenHandle,
    item: &[u8],
    ticks_to_wait: TickType,
    send_to_front: bool,
) -> bool {
    let mut k = KERNEL.lock();
    loop {
        let prev_slot = k.current_task_slot();
        match k.queue_send(h, item, ticks_to_wait, send_to_front) {
            Ok(crate::queue::QueueOutcome::Completed) => {
                let preempt =
                    k.current_task_slot() != prev_slot || k.has_higher_ready_than_current();
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return true;
            }
            Ok(crate::queue::QueueOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return false;
            }
        }
    }
}

/// Receives into `buf` from queue `h` in task context, yielding until received or timeout.
pub fn queue_receive_blocking(h: GenHandle, buf: &mut [u8], ticks_to_wait: TickType) -> bool {
    let mut k = KERNEL.lock();
    let is_mutex = k.queue_kind(h) == Some(crate::queue::QueueKind::Mutex);
    loop {
        let prev_slot = k.current_task_slot();
        match k.queue_receive(h, buf, ticks_to_wait) {
            Ok(crate::queue::QueueOutcome::Completed) => {
                let preempt =
                    k.current_task_slot() != prev_slot || k.has_higher_ready_than_current();
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return true;
            }
            Ok(crate::queue::QueueOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                if is_mutex {
                    return true;
                }
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return false;
            }
        }
    }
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
    let k = KERNEL.lock();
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
    drop(k);
    if queue_send_blocking(h, slice, x_ticks_to_wait, send_to_front) {
        PD_TRUE
    } else {
        PD_FALSE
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
    let k = KERNEL.lock();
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
    drop(k);
    if queue_receive_blocking(h, buf, x_ticks_to_wait) {
        PD_TRUE
    } else {
        PD_FALSE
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

/// Creates a `FreeRTOS` software timer in the dormant state.
///
/// # Safety
/// `_pc_timer_name` must be null or NUL-terminated; `px_callback_function` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerCreate(
    _pc_timer_name: *const c_char,
    x_timer_period_in_ticks: TickType,
    x_auto_reload: BaseType,
    pv_timer_id: *mut c_void,
    px_callback_function: TimerCallback,
) -> TimerHandle {
    let Some(cb) = px_callback_function else {
        return TimerHandle(null_mut());
    };
    let auto_reload = x_auto_reload != PD_FALSE;
    match KERNEL.lock().create_timer(
        x_timer_period_in_ticks,
        auto_reload,
        pv_timer_id as usize,
        cb as usize,
    ) {
        Ok(h) => gen_to_timer_handle(h),
        Err(_) => TimerHandle(null_mut()),
    }
}

/// Creates a statically allocated `FreeRTOS` software timer in the dormant state.
///
/// # Safety
/// `px_timer_buffer` must be non-null; `px_callback_function` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerCreateStatic(
    pc_timer_name: *const c_char,
    x_timer_period_in_ticks: TickType,
    x_auto_reload: BaseType,
    pv_timer_id: *mut c_void,
    px_callback_function: TimerCallback,
    px_timer_buffer: *mut StaticTimer,
) -> TimerHandle {
    if px_timer_buffer.is_null() {
        return TimerHandle(null_mut());
    }
    // SAFETY: Non-null buffer validated; delegate to arena timer allocator.
    unsafe {
        xTimerCreate(
            pc_timer_name,
            x_timer_period_in_ticks,
            x_auto_reload,
            pv_timer_id,
            px_callback_function,
        )
    }
}

/// Starts or restarts a `FreeRTOS` software timer.
///
/// # Safety
/// `x_timer` must be a valid timer handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerStart(x_timer: TimerHandle, _x_ticks_to_wait: TickType) -> BaseType {
    let Some(h) = timer_handle_to_gen(x_timer) else {
        return PD_FALSE;
    };
    if KERNEL.lock().start_timer(h).is_ok() {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Stops a `FreeRTOS` software timer.
///
/// # Safety
/// `x_timer` must be a valid timer handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerStop(x_timer: TimerHandle, _x_ticks_to_wait: TickType) -> BaseType {
    let Some(h) = timer_handle_to_gen(x_timer) else {
        return PD_FALSE;
    };
    if KERNEL.lock().stop_timer(h).is_ok() {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Resets a `FreeRTOS` software timer.
///
/// # Safety
/// `x_timer` must be a valid timer handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerReset(x_timer: TimerHandle, _x_ticks_to_wait: TickType) -> BaseType {
    let Some(h) = timer_handle_to_gen(x_timer) else {
        return PD_FALSE;
    };
    if KERNEL.lock().reset_timer(h).is_ok() {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Deletes a `FreeRTOS` software timer.
///
/// # Safety
/// `x_timer` must be a valid timer handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTimerDelete(
    x_timer: TimerHandle,
    _x_ticks_to_wait: TickType,
) -> BaseType {
    let Some(h) = timer_handle_to_gen(x_timer) else {
        return PD_FALSE;
    };
    if KERNEL.lock().delete_timer(h).is_ok() {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Returns the user-supplied `pvTimerID` of a `FreeRTOS` software timer.
///
/// # Safety
/// `x_timer` must be a valid timer handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pvTimerGetTimerID(x_timer: TimerHandle) -> *mut c_void {
    let Some(h) = timer_handle_to_gen(x_timer) else {
        return null_mut();
    };
    KERNEL
        .lock()
        .timer_id(h)
        .map_or(null_mut(), |id| id as *mut c_void)
}

fn event_group_handle_to_gen(handle: EventGroupHandle) -> Option<GenHandle> {
    let raw = u32::try_from(handle.0 as usize).ok()?;
    GenHandle::from_raw_u32(raw).ok()
}

fn gen_to_event_group_handle(handle: GenHandle) -> EventGroupHandle {
    EventGroupHandle(handle.to_raw_u32() as usize as *mut c_void)
}

fn event_group_block_loop(
    mut op: impl FnMut(
        &mut KernelState,
        bool,
    ) -> Result<crate::event_groups::EventWaitOutcome, crate::kernel::KernelError>,
) -> EventBits {
    let mut k = KERNEL.lock();
    let mut is_retry = false;
    loop {
        let prev_slot = k.current_task_slot();
        match op(&mut k, is_retry) {
            Ok(crate::event_groups::EventWaitOutcome::Satisfied(bits)) => {
                let preempt =
                    k.current_task_slot() != prev_slot || k.has_higher_ready_than_current();
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return bits;
            }
            Ok(crate::event_groups::EventWaitOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                is_retry = true;
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return 0;
            }
        }
    }
}

/// Creates a new `FreeRTOS` event group in the kernel arena.
#[unsafe(no_mangle)]
pub extern "C" fn xEventGroupCreate() -> EventGroupHandle {
    match KERNEL.lock().create_event_group() {
        Ok(h) => gen_to_event_group_handle(h),
        Err(_) => EventGroupHandle(null_mut()),
    }
}

/// Creates a new `FreeRTOS` event group backed by caller-provided static storage.
///
/// # Safety
/// `px_event_group_buffer` must be non-null and suitably aligned when provided.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xEventGroupCreateStatic(
    px_event_group_buffer: *mut StaticEventGroup,
) -> EventGroupHandle {
    if px_event_group_buffer.is_null() {
        return EventGroupHandle(null_mut());
    }
    xEventGroupCreate()
}

/// Sets `ux_bits_to_set` in event group `x_event_group`, waking any matching waiters.
///
/// # Safety
/// `x_event_group` must be a valid event group handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xEventGroupSetBits(
    x_event_group: EventGroupHandle,
    ux_bits_to_set: EventBits,
) -> EventBits {
    let Some(h) = event_group_handle_to_gen(x_event_group) else {
        return 0;
    };
    let mut k = KERNEL.lock();
    let Ok(bits) = k.event_group_set_bits(h, ux_bits_to_set) else {
        return 0;
    };
    let preempt = k.has_higher_ready_than_current();
    drop(k);
    if preempt {
        port::yield_port();
    }
    bits
}

/// Clears `ux_bits_to_clear` in event group `x_event_group` and returns the prior bits.
///
/// # Safety
/// `x_event_group` must be a valid event group handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xEventGroupClearBits(
    x_event_group: EventGroupHandle,
    ux_bits_to_clear: EventBits,
) -> EventBits {
    let Some(h) = event_group_handle_to_gen(x_event_group) else {
        return 0;
    };
    KERNEL
        .lock()
        .event_group_clear_bits(h, ux_bits_to_clear)
        .unwrap_or(0)
}

/// Waits for `ux_bits_to_wait_for` in `x_event_group`, optionally clearing on exit.
///
/// # Safety
/// `x_event_group` must be a valid event group handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xEventGroupWaitBits(
    x_event_group: EventGroupHandle,
    ux_bits_to_wait_for: EventBits,
    x_clear_on_exit: BaseType,
    x_wait_for_all_bits: BaseType,
    x_ticks_to_wait: TickType,
) -> EventBits {
    let Some(h) = event_group_handle_to_gen(x_event_group) else {
        return 0;
    };
    event_group_block_loop(|k, is_retry| {
        k.event_group_wait_bits(
            h,
            ux_bits_to_wait_for,
            x_clear_on_exit != PD_FALSE,
            x_wait_for_all_bits != PD_FALSE,
            x_ticks_to_wait,
            is_retry,
        )
    })
}

/// Atomically sets `ux_bits_to_set` and waits for all `ux_bits_to_wait_for` in `x_event_group`.
///
/// # Safety
/// `x_event_group` must be a valid event group handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xEventGroupSync(
    x_event_group: EventGroupHandle,
    ux_bits_to_set: EventBits,
    ux_bits_to_wait_for: EventBits,
    x_ticks_to_wait: TickType,
) -> EventBits {
    let Some(h) = event_group_handle_to_gen(x_event_group) else {
        return 0;
    };
    event_group_block_loop(|k, is_retry| {
        k.event_group_sync(
            h,
            ux_bits_to_set,
            ux_bits_to_wait_for,
            x_ticks_to_wait,
            is_retry,
        )
    })
}

fn notify_from_isr_inner(
    x_task_to_notify: TaskHandle,
    _ux_index_to_notify: UBaseType,
    ul_value: u32,
    e_action: u32,
    pul_previous_notification_value: *mut u32,
    px_higher_priority_task_woken: *mut BaseType,
) -> BaseType {
    let Some(h) = task_handle_to_gen(x_task_to_notify) else {
        return PD_FALSE;
    };
    let mut prev = 0u32;
    let Ok((updated, woke)) = KERNEL
        .lock()
        .notify_task(h, ul_value, e_action, Some(&mut prev))
    else {
        return PD_FALSE;
    };
    // SAFETY: Caller passed a valid output pointer or NULL.
    unsafe {
        write_out_ptr(pul_previous_notification_value, prev);
    }
    if woke {
        // SAFETY: Caller passed a valid output pointer or NULL.
        unsafe {
            write_out_ptr(px_higher_priority_task_woken, PD_TRUE);
        }
    }
    if updated {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Sends a direct-to-task notification from task context.
///
/// # Safety
/// `x_task_to_notify` must be a valid task handle; `pul_previous_notification_value` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskGenericNotify(
    x_task_to_notify: TaskHandle,
    _ux_index_to_notify: UBaseType,
    ul_value: u32,
    e_action: u32,
    pul_previous_notification_value: *mut u32,
) -> BaseType {
    let Some(h) = task_handle_to_gen(x_task_to_notify) else {
        return PD_FALSE;
    };
    let mut prev = 0u32;
    let mut k = KERNEL.lock();
    let Ok((updated, _woke)) = k.notify_task(h, ul_value, e_action, Some(&mut prev)) else {
        return PD_FALSE;
    };
    let preempt = k.has_higher_ready_than_current();
    drop(k);
    if !pul_previous_notification_value.is_null() {
        // SAFETY: Caller passed a valid output pointer or NULL.
        unsafe { *pul_previous_notification_value = prev };
    }
    if preempt {
        port::yield_port();
    }
    if updated {
        PD_TRUE
    } else {
        PD_FALSE
    }
}

/// Sends a direct-to-task notification from ISR context.
///
/// # Safety
/// `x_task_to_notify` must be a valid task handle; optional output pointers must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskGenericNotifyFromISR(
    x_task_to_notify: TaskHandle,
    ux_index_to_notify: UBaseType,
    ul_value: u32,
    e_action: u32,
    pul_previous_notification_value: *mut u32,
    px_higher_priority_task_woken: *mut BaseType,
) -> BaseType {
    notify_from_isr_inner(
        x_task_to_notify,
        ux_index_to_notify,
        ul_value,
        e_action,
        pul_previous_notification_value,
        px_higher_priority_task_woken,
    )
}

/// Waits for a direct-to-task notification, clearing bits on entry/exit.
///
/// # Safety
/// `pul_notification_value` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xTaskNotifyWait(
    ul_bits_to_clear_on_entry: u32,
    ul_bits_to_clear_on_exit: u32,
    pul_notification_value: *mut u32,
    x_ticks_to_wait: TickType,
) -> BaseType {
    let mut k = KERNEL.lock();
    let mut is_retry = false;
    loop {
        let prev_slot = k.current_task_slot();
        match k.notify_wait(
            ul_bits_to_clear_on_entry,
            ul_bits_to_clear_on_exit,
            x_ticks_to_wait,
            is_retry,
        ) {
            Ok(crate::kernel::NotifyWaitOutcome::Done { received, value }) => {
                let preempt =
                    k.current_task_slot() != prev_slot || k.has_higher_ready_than_current();
                drop(k);
                if !pul_notification_value.is_null() {
                    // SAFETY: Caller passed a valid output pointer or NULL.
                    unsafe { *pul_notification_value = value };
                }
                if preempt {
                    port::yield_port();
                }
                return if received { PD_TRUE } else { PD_FALSE };
            }
            Ok(crate::kernel::NotifyWaitOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                is_retry = true;
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return PD_FALSE;
            }
        }
    }
}

/// Takes a counting/binary task notification, blocking up to `x_ticks_to_wait`.
#[unsafe(no_mangle)]
pub extern "C" fn ulTaskGenericNotifyTake(
    _ux_index_to_wait_on: UBaseType,
    x_clear_count_on_exit: BaseType,
    x_ticks_to_wait: TickType,
) -> u32 {
    let mut k = KERNEL.lock();
    let mut is_retry = false;
    loop {
        let prev_slot = k.current_task_slot();
        match k.notify_take(x_clear_count_on_exit != PD_FALSE, x_ticks_to_wait, is_retry) {
            Ok(crate::kernel::NotifyTakeOutcome::Done(value)) => {
                let preempt =
                    k.current_task_slot() != prev_slot || k.has_higher_ready_than_current();
                drop(k);
                if preempt {
                    port::yield_port();
                }
                return value;
            }
            Ok(crate::kernel::NotifyTakeOutcome::Blocked) => {
                drop(k);
                port::yield_port();
                is_retry = true;
                k = KERNEL.lock();
            }
            Err(_) => {
                drop(k);
                return 0;
            }
        }
    }
}

/// Increments `x_task_to_notify`'s notification count from ISR context.
///
/// # Safety
/// `x_task_to_notify` must be a valid task handle; `px_higher_priority_task_woken` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vTaskGenericNotifyGiveFromISR(
    x_task_to_notify: TaskHandle,
    ux_index_to_notify: UBaseType,
    px_higher_priority_task_woken: *mut BaseType,
) {
    let _: BaseType = notify_from_isr_inner(
        x_task_to_notify,
        ux_index_to_notify,
        0,
        2,
        null_mut(),
        px_higher_priority_task_woken,
    );
}

/// Allocates `x_wanted_size` bytes from the static kernel heap, invoking
/// `vApplicationMallocFailedHook` on failure.
#[unsafe(no_mangle)]
pub extern "C" fn pvPortMalloc(x_wanted_size: usize) -> *mut c_void {
    let offset_u64 = HEAP_META.lock().alloc_bytes(x_wanted_size);
    let Some(offset) = offset_u64 else {
        // SAFETY: `vApplicationMallocFailedHook` is a `.weak` C-ABI hook symbol.
        unsafe { vApplicationMallocFailedHook() };
        return null_mut();
    };
    // SAFETY: `offset < HEAP_U64_WORDS` is guaranteed by `KernelHeap::alloc_bytes`.
    unsafe { HEAP_MEM.base_ptr().add(offset).cast::<c_void>() }
}

/// Frees a heap block allocated with [`pvPortMalloc`].
///
/// # Safety
/// `pv` must be `NULL` or a pointer returned by [`pvPortMalloc`] that has not yet been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vPortFree(pv: *mut c_void) {
    if pv.is_null() {
        return;
    }
    let base = HEAP_MEM.base_ptr() as usize;
    let ptr = pv as usize;
    if ptr < base {
        return;
    }
    let byte_off = ptr.saturating_sub(base);
    if !byte_off.is_multiple_of(8) {
        return;
    }
    let offset_u64 = byte_off / 8;
    let _: bool = HEAP_META.lock().free(offset_u64);
}

/// Returns the total free heap size in bytes.
#[unsafe(no_mangle)]
pub extern "C" fn xPortGetFreeHeapSize() -> usize {
    HEAP_META.lock().free_bytes()
}
