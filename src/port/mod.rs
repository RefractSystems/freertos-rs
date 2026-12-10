//! Architecture-specific context-switch ports for `freertos-rs`.

#[cfg(all(
    target_arch = "arm",
    target_os = "none",
    not(freertos_rs_cm33),
    not(freertos_rs_cm0p)
))]
pub mod cortex_m4;

#[cfg(all(target_arch = "arm", target_os = "none", freertos_rs_cm33))]
pub mod cortex_m33;

#[cfg(all(target_arch = "arm", target_os = "none", freertos_rs_cm0p))]
pub mod cortex_m0;

#[cfg(all(target_arch = "riscv32", target_os = "none"))]
pub mod riscv32;

#[cfg(not(any(
    all(target_arch = "arm", target_os = "none"),
    all(target_arch = "riscv32", target_os = "none")
)))]
pub mod stub {
    /// Initializes a task stack frame (host/stub no-op).
    #[must_use]
    pub fn init_task_stack(stack_top_addr: usize, _entry: usize, _arg: usize) -> usize {
        stack_top_addr
    }

    /// Triggers a context switch (host/stub no-op).
    pub fn yield_port() {}

    /// Enters a hardware critical section (host/stub no-op).
    pub fn enter_critical_port() {}

    /// Exits a hardware critical section (host/stub no-op).
    pub fn exit_critical_port() {}

    /// Saves interrupt state (host/stub no-op).
    #[must_use]
    pub const fn irq_save() -> u32 {
        0
    }

    /// Restores interrupt state (host/stub no-op).
    pub const fn irq_restore(_prev: u32) {}

    /// Starts the hardware scheduler (host/stub no-op).
    pub fn start_scheduler_port(_first_sp_ptr: *mut usize) {}

    /// Updates the active task stack-pointer slot address (host/stub no-op).
    pub fn set_current_sp_ptr(_sp_ptr: *mut usize) {}

    /// Updates the hardware stack-limit register bound (host/stub no-op).
    pub fn set_current_psplim(_stack_base: usize) {}
}

#[cfg(all(
    target_arch = "arm",
    target_os = "none",
    not(freertos_rs_cm33),
    not(freertos_rs_cm0p)
))]
pub use cortex_m4::{
    enter_critical_port, exit_critical_port, init_task_stack, irq_restore, irq_save,
    set_current_sp_ptr, start_scheduler_port, yield_port,
};

#[cfg(all(
    target_arch = "arm",
    target_os = "none",
    not(freertos_rs_cm33),
    not(freertos_rs_cm0p)
))]
/// Updates the hardware stack-limit register bound (no-op on Cortex-M4).
pub fn set_current_psplim(_stack_base: usize) {}

#[cfg(all(target_arch = "arm", target_os = "none", freertos_rs_cm0p))]
pub use cortex_m0::{
    enter_critical_port, exit_critical_port, init_task_stack, irq_restore, irq_save,
    set_current_sp_ptr, start_scheduler_port, yield_port,
};

#[cfg(all(target_arch = "arm", target_os = "none", freertos_rs_cm0p))]
/// Updates the hardware stack-limit register bound (no-op on Cortex-M0+).
pub fn set_current_psplim(_stack_base: usize) {}

#[cfg(all(target_arch = "arm", target_os = "none", freertos_rs_cm33))]
pub use cortex_m33::{
    enter_critical_port, exit_critical_port, init_task_stack, irq_restore, irq_save,
    set_current_psplim, set_current_sp_ptr, start_scheduler_port, yield_port,
};

#[cfg(all(target_arch = "riscv32", target_os = "none"))]
pub use riscv32::{
    enter_critical_port, exit_critical_port, init_task_stack, irq_restore, irq_save,
    set_current_sp_ptr, start_scheduler_port, yield_port,
};

#[cfg(all(target_arch = "riscv32", target_os = "none"))]
/// Updates the hardware stack-limit register bound (no-op on RISC-V).
pub fn set_current_psplim(_stack_base: usize) {}

#[cfg(not(any(
    all(target_arch = "arm", target_os = "none"),
    all(target_arch = "riscv32", target_os = "none")
)))]
pub use stub::{
    enter_critical_port, exit_critical_port, init_task_stack, irq_restore, irq_save,
    set_current_psplim, set_current_sp_ptr, start_scheduler_port, yield_port,
};
