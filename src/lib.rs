//! `freertos-rs`: Safe, `#![no_std]` Rust implementation of the `FreeRTOS` kernel
//! with 1:1 C-ABI parity for ARM Cortex-M4 (`thumbv7em-none-eabihf`) and
//! RISC-V RV32IMAC (`riscv32imac-unknown-none-elf`).

#![cfg_attr(all(not(test), target_os = "none"), no_std)]

pub mod event_groups;
pub mod ffi;
pub mod heap;
pub mod kernel;
pub mod list;
pub mod port;
pub mod queue;
pub mod sync;
pub mod timers;
pub mod types;
#[cfg(kani)]
pub mod verify;

#[cfg(all(not(test), target_os = "none", freertos_rs_panic_handler))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
