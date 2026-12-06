//! RISC-V 32-bit (`riscv32imc-unknown-none-elf` / `riscv32imac-unknown-none-elf`) `FreeRTOS` port.
//!
//! Implements `freertos_risc_v_trap_handler`, `xPortStartFirstTask`, `ecall` yield,
//! `mstatus.MIE` critical sections, and 32-word task stack frame initialization.

use core::arch::naked_asm;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

/// Pointer to the current task's `TaskControlBlock::stack_ptr` field.
#[unsafe(no_mangle)]
pub static CURRENT_TCB_SP_PTR: AtomicPtr<usize> = AtomicPtr::new(null_mut());

static CRITICAL_NESTING: AtomicU32 = AtomicU32::new(0);

/// `mstatus` initial value: `MPP = 3` (Machine mode), `MPIE = 1`.
const INITIAL_MSTATUS: u32 = 0x1880;

/// Initializes a 32-word RISC-V task stack frame (16-byte aligned).
#[must_use]
pub fn init_task_stack(stack_top_addr: usize, entry: usize, arg: usize) -> usize {
    let mut sp = stack_top_addr & !0xF;
    sp = sp.saturating_sub(32 * 4);
    let dst = sp as *mut u32;
    for i in 0..32 {
        let val = match i {
            6 => arg as u32,
            28 => entry as u32,
            29 => INITIAL_MSTATUS,
            _ => 0,
        };
        // SAFETY: `sp` lies within the caller-allocated task stack buffer.
        unsafe { dst.add(i).write_volatile(val) };
    }
    sp
}

/// Updates `CURRENT_TCB_SP_PTR` to point to the active task's `stack_ptr` field.
pub fn set_current_sp_ptr(sp_ptr: *mut usize) {
    CURRENT_TCB_SP_PTR.store(sp_ptr, Ordering::Release);
}

/// Triggers a synchronous context switch via `ecall`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vPortYield() {
    yield_port();
}

/// Triggers a synchronous context switch via `ecall`.
pub fn yield_port() {
    // SAFETY: `ecall` traps into `freertos_risc_v_trap_handler`.
    unsafe {
        core::arch::asm!("ecall", options(nostack, preserves_flags));
    }
}

/// Enters a `mstatus.MIE`-disabled critical section with nesting tracking.
pub fn enter_critical_port() {
    // SAFETY: Clears `mstatus.MIE` (bit 3).
    unsafe {
        core::arch::asm!("csrci mstatus, 8", options(nostack, preserves_flags));
    }
    let cur = CRITICAL_NESTING.load(Ordering::Relaxed);
    CRITICAL_NESTING.store(cur.saturating_add(1), Ordering::Relaxed);
}

/// Exits a `mstatus.MIE`-disabled critical section when nesting reaches `0`.
pub fn exit_critical_port() {
    let cur = CRITICAL_NESTING.load(Ordering::Relaxed);
    if cur <= 1 {
        CRITICAL_NESTING.store(0, Ordering::Relaxed);
        // SAFETY: Sets `mstatus.MIE` (bit 3).
        unsafe {
            core::arch::asm!("csrsi mstatus, 8", options(nostack, preserves_flags));
        }
    } else {
        CRITICAL_NESTING.store(cur.saturating_sub(1), Ordering::Relaxed);
    }
}

/// Saves `mstatus` and disables machine interrupts (`MIE`).
#[must_use]
pub fn irq_save() -> u32 {
    let prev: u32;
    // SAFETY: Atomically reads `mstatus` and clears bit 3 (`MIE`).
    unsafe {
        core::arch::asm!(
            "csrrci {prev}, mstatus, 8",
            prev = out(reg) prev,
            options(nostack, preserves_flags),
        );
    }
    prev
}

/// Restores `mstatus.MIE` from `prev`.
pub fn irq_restore(prev: u32) {
    if (prev & 8) != 0 {
        // SAFETY: Re-enables `mstatus.MIE` because it was enabled before `irq_save`.
        unsafe {
            core::arch::asm!("csrsi mstatus, 8", options(nostack, preserves_flags));
        }
    }
}

core::arch::global_asm!(
    ".weak vApplicationStackOverflowHook",
    "vApplicationStackOverflowHook:",
    "ret",
    ".weak vApplicationMallocFailedHook",
    "vApplicationMallocFailedHook:",
    "ret",
    ".weak vPortExternalIrqDispatch",
    "vPortExternalIrqDispatch:",
    "ret",
    ".weak vPortTimerRearm",
    "vPortTimerRearm:",
    "ret",
);

/// Installs `freertos_risc_v_trap_handler`, enables timer/software IRQs, and launches
/// the first task.
pub fn start_scheduler_port(first_sp_ptr: *mut usize) {
    CRITICAL_NESTING.store(0, Ordering::Relaxed);
    set_current_sp_ptr(first_sp_ptr);

    let mie_bits: u32 = (1 << 11) | (1 << 7) | (1 << 3);
    // SAFETY: Configures `mtvec` and `mie` and transfers control to `xPortStartFirstTask`.
    unsafe {
        core::arch::asm!(
            "csrw mtvec, {trap}",
            "csrs mie, {mie}",
            trap = in(reg) freertos_risc_v_trap_handler as *const () as usize,
            mie = in(reg) mie_bits,
            options(nostack),
        );
        xPortStartFirstTask();
    }
}

/// RISC-V machine-mode trap handler for `ecall` yields and timer ticks.
///
/// # Safety
/// Must only be invoked by hardware trap entry via `mtvec`.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn freertos_risc_v_trap_handler() {
    naked_asm!(
        "addi sp, sp, -128",
        "sw ra, 0(sp)",
        "sw t0, 4(sp)",
        "sw t1, 8(sp)",
        "sw t2, 12(sp)",
        "sw s0, 16(sp)",
        "sw s1, 20(sp)",
        "sw a0, 24(sp)",
        "sw a1, 28(sp)",
        "sw a2, 32(sp)",
        "sw a3, 36(sp)",
        "sw a4, 40(sp)",
        "sw a5, 44(sp)",
        "sw a6, 48(sp)",
        "sw a7, 52(sp)",
        "sw s2, 56(sp)",
        "sw s3, 60(sp)",
        "sw s4, 64(sp)",
        "sw s5, 68(sp)",
        "sw s6, 72(sp)",
        "sw s7, 76(sp)",
        "sw s8, 80(sp)",
        "sw s9, 84(sp)",
        "sw s10, 88(sp)",
        "sw s11, 92(sp)",
        "sw t3, 96(sp)",
        "sw t4, 100(sp)",
        "sw t5, 104(sp)",
        "sw t6, 108(sp)",
        "csrr t0, mepc",
        "sw t0, 112(sp)",
        "csrr t0, mstatus",
        "sw t0, 116(sp)",
        "la t0, CURRENT_TCB_SP_PTR",
        "lw t1, 0(t0)",
        "beqz t1, 1f",
        "sw sp, 0(t1)",
        "1:",
        "csrr t0, mcause",
        "bgez t0, 2f",
        "li t1, 0x80000007",
        "bne t0, t1, 4f",
        "call xTaskIncrementTick",
        "call vPortTimerRearm",
        "j 3f",
        "4:",
        "mv a0, t0",
        "call vPortExternalIrqDispatch",
        "j 3f",
        "2:",
        "lw t0, 112(sp)",
        "addi t0, t0, 4",
        "sw t0, 112(sp)",
        "3:",
        "call vTaskSwitchContext",
        "la t0, CURRENT_TCB_SP_PTR",
        "lw t1, 0(t0)",
        "lw sp, 0(t1)",
        "lw t0, 116(sp)",
        "csrw mstatus, t0",
        "lw t0, 112(sp)",
        "csrw mepc, t0",
        "lw ra, 0(sp)",
        "lw t0, 4(sp)",
        "lw t1, 8(sp)",
        "lw t2, 12(sp)",
        "lw s0, 16(sp)",
        "lw s1, 20(sp)",
        "lw a0, 24(sp)",
        "lw a1, 28(sp)",
        "lw a2, 32(sp)",
        "lw a3, 36(sp)",
        "lw a4, 40(sp)",
        "lw a5, 44(sp)",
        "lw a6, 48(sp)",
        "lw a7, 52(sp)",
        "lw s2, 56(sp)",
        "lw s3, 60(sp)",
        "lw s4, 64(sp)",
        "lw s5, 68(sp)",
        "lw s6, 72(sp)",
        "lw s7, 76(sp)",
        "lw s8, 80(sp)",
        "lw s9, 84(sp)",
        "lw s10, 88(sp)",
        "lw s11, 92(sp)",
        "lw t3, 96(sp)",
        "lw t4, 100(sp)",
        "lw t5, 104(sp)",
        "lw t6, 108(sp)",
        "addi sp, sp, 128",
        "mret",
    );
}

/// Restores the first task's context and enters it via `mret`.
///
/// # Safety
/// Must only be called once by `start_scheduler_port` after `CURRENT_TCB_SP_PTR`
/// is initialized.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn xPortStartFirstTask() -> ! {
    naked_asm!(
        "la t0, CURRENT_TCB_SP_PTR",
        "lw t1, 0(t0)",
        "lw sp, 0(t1)",
        "lw t0, 116(sp)",
        "csrw mstatus, t0",
        "lw t0, 112(sp)",
        "csrw mepc, t0",
        "lw ra, 0(sp)",
        "lw t0, 4(sp)",
        "lw t1, 8(sp)",
        "lw t2, 12(sp)",
        "lw s0, 16(sp)",
        "lw s1, 20(sp)",
        "lw a0, 24(sp)",
        "lw a1, 28(sp)",
        "lw a2, 32(sp)",
        "lw a3, 36(sp)",
        "lw a4, 40(sp)",
        "lw a5, 44(sp)",
        "lw a6, 48(sp)",
        "lw a7, 52(sp)",
        "lw s2, 56(sp)",
        "lw s3, 60(sp)",
        "lw s4, 64(sp)",
        "lw s5, 68(sp)",
        "lw s6, 72(sp)",
        "lw s7, 76(sp)",
        "lw s8, 80(sp)",
        "lw s9, 84(sp)",
        "lw s10, 88(sp)",
        "lw s11, 92(sp)",
        "lw t3, 96(sp)",
        "lw t4, 100(sp)",
        "lw t5, 104(sp)",
        "lw t6, 108(sp)",
        "addi sp, sp, 128",
        "mret",
    );
}
