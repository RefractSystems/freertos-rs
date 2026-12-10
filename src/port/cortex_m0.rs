//! ARM Cortex-M0+ (`thumbv6m-none-eabi`) `FreeRTOS` port.
//!
//! Implements pure Thumb-1 `SVC_Handler`, `PendSV_Handler`, `SysTick_Handler`,
//! `PRIMASK` critical sections, `vPortConfigureSysTick`, and `NVIC_SHPR3` setup.

use core::arch::naked_asm;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

use crate::types::PD_TRUE;

const NVIC_ICSR: *mut u32 = 0xE000_ED04 as *mut u32;
const NVIC_SHPR3: *mut u32 = 0xE000_ED20 as *mut u32;
const SYST_CSR: *mut u32 = 0xE000_E010 as *mut u32;
const SYST_RVR: *mut u32 = 0xE000_E014 as *mut u32;
const SYST_CVR: *mut u32 = 0xE000_E018 as *mut u32;

const PENDSVSET_BIT: u32 = 1 << 28;
const INITIAL_XPSR: u32 = 0x0100_0000;
/// Default 48 MHz / 1000 Hz - 1 = 47999 (overridable via `vPortConfigureSysTick`).
const SYSTICK_RELOAD_1MS: u32 = 47_999;
const SYSTICK_MAX_RELOAD: u32 = 0x00FF_FFFF;

static SYSTICK_RELOAD: AtomicU32 = AtomicU32::new(SYSTICK_RELOAD_1MS);

/// Configures the Cortex-M0+ `SysTick` reload value for `cpu_hz` and `tick_hz`.
#[unsafe(no_mangle)]
pub extern "C" fn vPortConfigureSysTick(cpu_hz: u32, tick_hz: u32) {
    if cpu_hz == 0 || tick_hz == 0 || cpu_hz < tick_hz {
        return;
    }
    let reload = (cpu_hz / tick_hz).saturating_sub(1).min(SYSTICK_MAX_RELOAD);
    SYSTICK_RELOAD.store(reload, Ordering::Release);
}

/// Pointer to the current task's `TaskControlBlock::stack_ptr` field.
#[unsafe(no_mangle)]
pub static CURRENT_TCB_SP_PTR: AtomicPtr<usize> = AtomicPtr::new(null_mut());

static CRITICAL_NESTING: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" {
    fn xTaskIncrementTick() -> i32;
}

extern "C" fn task_exit_trap() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// Initializes a Cortex-M0+ task stack with the 16-word Thumb-1 frame
/// (`r4-r7`, `r8-r11`, `r0-r3`, `r12`, `lr`, `pc`, `xPSR`).
#[must_use]
pub fn init_task_stack(stack_top_addr: usize, entry: usize, arg: usize) -> usize {
    let mut sp = stack_top_addr & !0x7;

    let words: [u32; 16] = [
        0,                                           // r4
        0,                                           // r5
        0,                                           // r6
        0,                                           // r7
        0,                                           // r8
        0,                                           // r9
        0,                                           // r10
        0,                                           // r11
        arg as u32,                                  // r0
        0,                                           // r1
        0,                                           // r2
        0,                                           // r3
        0,                                           // r12
        task_exit_trap as *const () as usize as u32, // lr
        (entry & !1) as u32,                         // pc
        INITIAL_XPSR,                                // xPSR
    ];

    sp = sp.saturating_sub(words.len() * 4);
    let dst = sp as *mut u32;
    for (i, &w) in words.iter().enumerate() {
        // SAFETY: `sp` lies within the caller-allocated task stack buffer.
        unsafe { dst.add(i).write_volatile(w) };
    }
    sp
}

/// Updates `CURRENT_TCB_SP_PTR` to point to the active task's `stack_ptr` field.
pub fn set_current_sp_ptr(sp_ptr: *mut usize) {
    CURRENT_TCB_SP_PTR.store(sp_ptr, Ordering::Release);
}

/// Triggers `PendSV` for a deferred context switch.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vPortYield() {
    yield_port();
}

/// Triggers `PendSV` via `ICSR.PENDSVSET`.
pub fn yield_port() {
    // SAFETY: Writing `PENDSVSET` to `NVIC_ICSR` requests a PendSV exception.
    unsafe {
        NVIC_ICSR.write_volatile(PENDSVSET_BIT);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

/// Enters a `PRIMASK` critical section with nesting tracking.
pub fn enter_critical_port() {
    // SAFETY: Disables interrupts via `cpsid i` on Cortex-M0+ before updating nesting.
    unsafe {
        core::arch::asm!("cpsid i", options(nostack, preserves_flags));
    }
    let nesting = CRITICAL_NESTING.load(Ordering::Relaxed);
    CRITICAL_NESTING.store(nesting.saturating_add(1), Ordering::Relaxed);
}

/// Exits a `PRIMASK` critical section, re-enabling interrupts when nesting hits `0`.
pub fn exit_critical_port() {
    let prev = CRITICAL_NESTING.load(Ordering::Relaxed);
    let next = prev.saturating_sub(1);
    CRITICAL_NESTING.store(next, Ordering::Relaxed);
    if next == 0 {
        // SAFETY: Re-enables interrupts via `cpsie i` when outermost section exits.
        unsafe {
            core::arch::asm!("cpsie i", options(nostack, preserves_flags));
        }
    }
}

/// Saves `PRIMASK` and disables interrupts.
#[must_use]
pub fn irq_save() -> u32 {
    let prev: u32;
    // SAFETY: Reads `PRIMASK` and disables interrupts via `cpsid i`.
    unsafe {
        core::arch::asm!(
            "mrs {prev}, primask",
            "cpsid i",
            prev = out(reg) prev,
            options(nostack, preserves_flags),
        );
    }
    prev
}

/// Restores `PRIMASK` to `prev`.
pub fn irq_restore(prev: u32) {
    // SAFETY: Restores the caller's saved `PRIMASK`.
    unsafe {
        core::arch::asm!(
            "msr primask, {prev}",
            prev = in(reg) prev,
            options(nostack, preserves_flags),
        );
    }
}

/// Configures `NVIC_SHPR3`, starts `SysTick`, and launches the first task via `svc 0`.
pub fn start_scheduler_port(first_sp_ptr: *mut usize) {
    set_current_sp_ptr(first_sp_ptr);

    // SAFETY: Configures standard Cortex-M0+ SCS/SysTick registers and executes `svc 0`.
    unsafe {
        let shpr3 = NVIC_SHPR3.read_volatile();
        NVIC_SHPR3.write_volatile(shpr3 | 0xFFFF_0000);

        SYST_CSR.write_volatile(0);
        SYST_CVR.write_volatile(0);
        SYST_RVR.write_volatile(SYSTICK_RELOAD.load(Ordering::Acquire));
        SYST_CSR.write_volatile(0x07); // CLKSOURCE | TICKINT | ENABLE

        core::arch::asm!("cpsie i", "dsb", "isb", "svc 0", options(noreturn),);
    }
}

/// Cortex-M0+ `SVCall` handler: restores the first task's context and starts execution.
///
/// # Safety
/// Must only be invoked by hardware `svc 0` exception entry after `CURRENT_TCB_SP_PTR`
/// is initialized.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn SVC_Handler() {
    naked_asm!(
        "ldr r3, =CURRENT_TCB_SP_PTR",
        "ldr r1, [r3]",
        "ldr r0, [r1]",
        "adds r0, #16",
        "ldmia r0!, {{r4-r7}}",
        "mov r8, r4",
        "mov r9, r5",
        "mov r10, r6",
        "mov r11, r7",
        "msr psp, r0",
        "subs r0, #32",
        "ldmia r0!, {{r4-r7}}",
        "cpsie i",
        "ldr r0, =0xFFFFFFFD",
        "mov lr, r0",
        "bx lr",
    );
}

core::arch::global_asm!(
    ".syntax unified",
    ".thumb",
    ".weak vApplicationStackOverflowHook",
    ".thumb_func",
    "vApplicationStackOverflowHook:",
    "bx lr",
    ".weak vApplicationMallocFailedHook",
    ".thumb_func",
    "vApplicationMallocFailedHook:",
    "bx lr",
);

/// Cortex-M0+ `PendSV` handler: saves outgoing `r4-r11` on `PSP`, switches task via
/// `vTaskSwitchContext`, and restores incoming `r4-r11`.
///
/// # Safety
/// Must only be invoked by hardware `PendSV` exception entry.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn PendSV_Handler() {
    naked_asm!(
        "mrs r0, psp",
        "ldr r3, =CURRENT_TCB_SP_PTR",
        "ldr r2, [r3]",
        "cmp r2, #0",
        "beq 1f",
        "subs r0, #32",
        "str r0, [r2]",
        "stmia r0!, {{r4-r7}}",
        "mov r4, r8",
        "mov r5, r9",
        "mov r6, r10",
        "mov r7, r11",
        "stmia r0!, {{r4-r7}}",
        "1:",
        "push {{r3, lr}}",
        "cpsid i",
        "bl vTaskSwitchContext",
        "cpsie i",
        "pop {{r3}}",
        "pop {{r0}}",
        "ldr r1, [r3]",
        "ldr r0, [r1]",
        "adds r0, #16",
        "ldmia r0!, {{r4-r7}}",
        "mov r8, r4",
        "mov r9, r5",
        "mov r10, r6",
        "mov r11, r7",
        "msr psp, r0",
        "subs r0, #32",
        "ldmia r0!, {{r4-r7}}",
        "ldr r0, =0xFFFFFFFD",
        "mov lr, r0",
        "bx lr",
    );
}

/// Cortex-M0+ `SysTick` handler: advances the kernel tick and pends `PendSV` if
/// a context switch is required.
///
/// # Safety
/// Must only be invoked by hardware `SysTick` exception entry.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SysTick_Handler() {
    let prev = irq_save();
    // SAFETY: Called with `PRIMASK` disabled.
    let need_yield = unsafe { xTaskIncrementTick() } == PD_TRUE;
    if need_yield {
        // SAFETY: Writing `PENDSVSET` to `NVIC_ICSR` requests PendSV.
        unsafe { NVIC_ICSR.write_volatile(PENDSVSET_BIT) };
    }
    irq_restore(prev);
}
