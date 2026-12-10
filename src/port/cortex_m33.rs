//! ARM Cortex-M33 (`thumbv8m.main-none-eabihf`) `FreeRTOS` port.
//!
//! Implements `SVC_Handler`, `PendSV_Handler` (with conditional FPU `s16-s31`
//! lazy-stacking via `EXC_RETURN` bit 4 and hardware `PSPLIM` stack-limit
//! programming), `SysTick_Handler`, `vPortEnableVFP`, and `NVIC_SHPR3` setup.

use core::arch::naked_asm;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};

use crate::types::PD_TRUE;

const NVIC_ICSR: *mut u32 = 0xE000_ED04 as *mut u32;
const NVIC_SHPR3: *mut u32 = 0xE000_ED20 as *mut u32;
const SCB_SHCSR: *mut u32 = 0xE000_ED24 as *mut u32;
const SCB_CPACR: *mut u32 = 0xE000_ED88 as *mut u32;
const FPU_FPCCR: *mut u32 = 0xE000_EF34 as *mut u32;
const SYST_CSR: *mut u32 = 0xE000_E010 as *mut u32;
const SYST_RVR: *mut u32 = 0xE000_E014 as *mut u32;
const SYST_CVR: *mut u32 = 0xE000_E018 as *mut u32;

const PENDSVSET_BIT: u32 = 1 << 28;
const USGFAULTENA_BIT: u32 = 1 << 18;
const INITIAL_XPSR: u32 = 0x0100_0000;
const INITIAL_EXC_RETURN: u32 = 0xFFFF_FFFD;
/// `configMAX_SYSCALL_INTERRUPT_PRIORITY` (`5 << (8 - 3)` = `0xA0`).
const MAX_SYSCALL_BASEPRI: u32 = 0xA0;
/// 64 MHz / 1000 Hz - 1 = 63999 (default when `vPortConfigureSysTick` is not called).
const SYSTICK_RELOAD_1MS: u32 = 63_999;
const SYSTICK_MAX_RELOAD: u32 = 0x00FF_FFFF;

static SYSTICK_RELOAD: AtomicU32 = AtomicU32::new(SYSTICK_RELOAD_1MS);

/// Configures the Cortex-M33 `SysTick` reload value for `cpu_hz` and `tick_hz`.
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

/// Hardware `PSPLIM` value (8-byte aligned stack base) for the current task.
#[unsafe(no_mangle)]
pub static CURRENT_TCB_PSPLIM: AtomicUsize = AtomicUsize::new(0);

static CRITICAL_NESTING: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" {
    fn xTaskIncrementTick() -> i32;
}

extern "C" fn task_exit_trap() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// Initializes a Cortex-M33 task stack with the 17-word initial exception frame.
///
/// Returns the initial `pxTopOfStack` address (pointing to `r4`).
#[must_use]
pub fn init_task_stack(stack_top_addr: usize, entry: usize, arg: usize) -> usize {
    let mut sp = stack_top_addr & !0x7;

    let words: [u32; 17] = [
        0,                                           // r4
        0,                                           // r5
        0,                                           // r6
        0,                                           // r7
        0,                                           // r8
        0,                                           // r9
        0,                                           // r10
        0,                                           // r11
        INITIAL_EXC_RETURN,                          // EXC_RETURN (Thread mode, PSP, no FPU)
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

/// Updates `CURRENT_TCB_PSPLIM` to the 8-byte aligned hardware `PSPLIM` bound.
pub fn set_current_psplim(stack_base: usize) {
    let limit = if stack_base == 0 {
        0
    } else {
        stack_base.saturating_add(7) & !0x7
    };
    CURRENT_TCB_PSPLIM.store(limit, Ordering::Release);
}

/// Enables the Cortex-M33 FPU (`CPACR`) and automatic lazy stacking (`FPCCR`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vPortEnableVFP() {
    // SAFETY: `SCB_CPACR` and `FPU_FPCCR` are standard Cortex-M33 SCS registers.
    unsafe {
        let cpacr = SCB_CPACR.read_volatile();
        SCB_CPACR.write_volatile(cpacr | 0x00F0_0000);
        let fpccr = FPU_FPCCR.read_volatile();
        FPU_FPCCR.write_volatile(fpccr | 0xC000_0000);
    }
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

/// Enters a `BASEPRI`-masked critical section with nesting tracking.
pub fn enter_critical_port() {
    // SAFETY: Sets `BASEPRI` to `MAX_SYSCALL_BASEPRI` to mask RTOS-safe IRQs.
    unsafe {
        core::arch::asm!(
            "msr basepri, {val}",
            "dsb",
            "isb",
            val = in(reg) MAX_SYSCALL_BASEPRI,
            options(nostack, preserves_flags),
        );
    }
    CRITICAL_NESTING.fetch_add(1, Ordering::Relaxed);
}

/// Exits a `BASEPRI`-masked critical section, unmasking when nesting hits `0`.
pub fn exit_critical_port() {
    let prev = CRITICAL_NESTING.fetch_sub(1, Ordering::Relaxed);
    if prev <= 1 {
        // SAFETY: Clears `BASEPRI` when outermost critical section exits.
        unsafe {
            core::arch::asm!(
                "msr basepri, {zero}",
                zero = in(reg) 0u32,
                options(nostack, preserves_flags),
            );
        }
    }
}

/// Saves `BASEPRI` and masks RTOS-safe interrupts to `MAX_SYSCALL_BASEPRI`.
#[must_use]
pub fn irq_save() -> u32 {
    let prev: u32;
    // SAFETY: Reads `BASEPRI` and raises it to `MAX_SYSCALL_BASEPRI` if needed.
    unsafe {
        core::arch::asm!(
            "mrs {prev}, basepri",
            prev = out(reg) prev,
            options(nostack, preserves_flags),
        );
        if prev == 0 || prev > MAX_SYSCALL_BASEPRI {
            core::arch::asm!(
                "msr basepri, {val}",
                "dsb",
                "isb",
                val = in(reg) MAX_SYSCALL_BASEPRI,
                options(nostack, preserves_flags),
            );
        }
    }
    prev
}

/// Restores `BASEPRI` to `prev`.
pub fn irq_restore(prev: u32) {
    // SAFETY: Restores the caller's saved `BASEPRI`.
    unsafe {
        core::arch::asm!(
            "msr basepri, {prev}",
            prev = in(reg) prev,
            options(nostack, preserves_flags),
        );
    }
}

/// Configures `NVIC_SHPR3`, enables `UsageFault` (for `PSPLIM` `STKOF`), enables VFP,
/// starts `SysTick`, and launches the first task via `svc 0`.
pub fn start_scheduler_port(first_sp_ptr: *mut usize) {
    set_current_sp_ptr(first_sp_ptr);

    // SAFETY: Configures standard Cortex-M33 SCS/SysTick registers and executes `svc 0`.
    unsafe {
        let shpr3 = NVIC_SHPR3.read_volatile();
        NVIC_SHPR3.write_volatile(shpr3 | 0xFFFF_0000);

        let shcsr = SCB_SHCSR.read_volatile();
        SCB_SHCSR.write_volatile(shcsr | USGFAULTENA_BIT);

        vPortEnableVFP();

        SYST_CSR.write_volatile(0);
        SYST_CVR.write_volatile(0);
        SYST_RVR.write_volatile(SYSTICK_RELOAD.load(Ordering::Acquire));
        SYST_CSR.write_volatile(0x07); // CLKSOURCE | TICKINT | ENABLE

        core::arch::asm!(
            "cpsie i",
            "cpsie f",
            "dsb",
            "isb",
            "svc 0",
            options(noreturn),
        );
    }
}

/// Cortex-M33 `SVCall` handler: programs `PSPLIM`, restores the first task's context,
/// and starts execution.
///
/// # Safety
/// Must only be invoked by hardware `svc 0` exception entry after `CURRENT_TCB_SP_PTR`
/// and `CURRENT_TCB_PSPLIM` are initialized.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn SVC_Handler() {
    naked_asm!(
        "ldr r3, =CURRENT_TCB_SP_PTR",
        "ldr r1, [r3]",
        "ldr r0, [r1]",
        "ldmia r0!, {{r4-r11, r14}}",
        "ldr r2, =CURRENT_TCB_PSPLIM",
        "ldr r2, [r2]",
        "msr psplim, r2",
        "msr psp, r0",
        "isb",
        "mov r0, #0",
        "msr basepri, r0",
        "bx r14",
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

/// Cortex-M33 `PendSV` handler: checks stack bounds/canary before pushing context,
/// switches task via `vTaskSwitchContext`, programs `PSPLIM`, and restores incoming context.
///
/// # Safety
/// Must only be invoked by hardware `PendSV` exception entry.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn PendSV_Handler() {
    naked_asm!(
        ".fpu fpv5-sp-d16",
        "mrs r0, psp",
        "isb",
        "ldr r3, =CURRENT_TCB_SP_PTR",
        "ldr r2, [r3]",
        "cbz r2, 1f",
        "stmdb sp!, {{r0, r2, r3, r14}}",
        "mov r1, #0xA0",
        "msr basepri, r1",
        "dsb",
        "isb",
        "mov r1, r2",
        "bl vPortCheckStackBeforeSwitch",
        "mov r1, #0",
        "msr basepri, r1",
        "ldmia sp!, {{r0, r2, r3, r14}}",
        "tst r14, #0x10",
        "it eq",
        "vstmdbeq r0!, {{s16-s31}}",
        "stmdb r0!, {{r4-r11, r14}}",
        "str r0, [r2]",
        "1:",
        "stmdb sp!, {{r3, r14}}",
        "mov r0, #0xA0",
        "msr basepri, r0",
        "dsb",
        "isb",
        "bl vTaskSwitchContext",
        "mov r0, #0",
        "msr basepri, r0",
        "ldmia sp!, {{r3, r14}}",
        "ldr r2, =CURRENT_TCB_PSPLIM",
        "ldr r2, [r2]",
        "msr psplim, r2",
        "ldr r1, [r3]",
        "ldr r0, [r1]",
        "ldmia r0!, {{r4-r11, r14}}",
        "tst r14, #0x10",
        "it eq",
        "vldmiaeq r0!, {{s16-s31}}",
        "msr psp, r0",
        "isb",
        "bx r14",
    );
}

/// Cortex-M33 `SysTick` handler: advances the kernel tick and pends `PendSV` if
/// a context switch is required.
///
/// # Safety
/// Must only be invoked by hardware `SysTick` exception entry.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SysTick_Handler() {
    // SAFETY: Masks RTOS-safe interrupts via `BASEPRI` around `xTaskIncrementTick`.
    unsafe {
        core::arch::asm!(
            "msr basepri, {val}",
            "dsb",
            "isb",
            val = in(reg) MAX_SYSCALL_BASEPRI,
            options(nostack, preserves_flags),
        );
        if xTaskIncrementTick() == PD_TRUE {
            NVIC_ICSR.write_volatile(PENDSVSET_BIT);
        }
        core::arch::asm!(
            "msr basepri, {zero}",
            zero = in(reg) 0u32,
            options(nostack, preserves_flags),
        );
    }
}
