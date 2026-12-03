# freertos-rs

An open-source, `#![no_std]` Rust implementation of the FreeRTOS kernel with **1:1 C-ABI parity** (`libfreertos_rs.a`) for ARM Cortex-M4 (`thumbv7em-none-eabihf`, e.g. Nordic nRF52840) and RISC-V RV32IMAC (`riscv32imac-unknown-none-elf`, e.g. Espressif ESP32-C6).

## Why `freertos-rs`?

* **Drop-in C-ABI compatibility**: Link unmodified C FreeRTOS applications and vendor HALs against `libfreertos_rs.a` using standard `FreeRTOS.h`, `task.h`, `queue.h`, and `semphr.h`.
* **Memory safety by design**: Index-based intrusive lists, generational `(slot, gen)` handles, pre-switch stack-overflow guards, and compile-time ISR/Task separation for native Rust callers.
* **Verified in deterministic multi-board simulation**: Tested end-to-end on multi-node nRF52840 and ESP32-C6 topologies in [VirtMCU](https://github.com/RefractSystems/virtmcu) via `virtmcu-ci`.

## License

Dual-licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
