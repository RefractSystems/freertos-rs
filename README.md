# freertos-rs

An open-source, `#![no_std]` Rust implementation of the FreeRTOS kernel with **1:1 C-ABI parity** (`libfreertos_rs.a`) for ARM Cortex-M4 (`thumbv7em-none-eabihf`, e.g. Nordic nRF52840) and RISC-V RV32IMAC (`riscv32imac-unknown-none-elf`, e.g. Espressif ESP32-C6).

## Why `freertos-rs`?

* **Drop-in C-ABI compatibility**: Link unmodified C FreeRTOS applications and vendor HALs against `libfreertos_rs.a` using standard `FreeRTOS.h`, `task.h`, `queue.h`, and `semphr.h`.
* **Memory safety by design**: Index-based intrusive lists, generational `(slot, gen)` handles, pre-switch stack-overflow guards, and compile-time ISR/Task separation for native Rust callers.
* **Formally checked & simulation-verified**: Core kernel modules forbid `unsafe` (`#![forbid(unsafe_code)]`), FFI/handle/heap/ring invariants are checked with **Kani** and **Verus**, and multi-node nRF52840 and ESP32-C6 topologies run end-to-end in [VirtMCU](https://github.com/RefractSystems/virtmcu) via `virtmcu-ci`.

---

## Drop-in C-ABI Quickstart (Swap `libfreertos.a` → `libfreertos_rs.a`)

Keep your existing C firmware (`main.c`, vendor HALs, and `#include "FreeRTOS.h"`, `"task.h"`, `"queue.h"`, `"semphr.h"`). Build `libfreertos_rs.a` for your target and link it in place of the C FreeRTOS sources:

```bash
# ARM Cortex-M4F (e.g. Nordic nRF52840)
cargo build --release --target thumbv7em-none-eabihf

# RISC-V RV32IMAC (e.g. Espressif ESP32-C6)
cargo build --release --target riscv32imac-unknown-none-elf
```

Link your unmodified C application against `target/<triple>/release/libfreertos_rs.a` using the headers in `include/`:

```bash
clang --target=arm-none-eabi -mcpu=cortex-m4 -mthumb -mfloat-abi=softfp -mfpu=fpv4-sp-d16 \
  -Os -ffreestanding -ffunction-sections -fdata-sections -nostdlib \
  -Iinclude -fuse-ld=lld -Tlinker.ld -Wl,--gc-sections \
  main.c target/thumbv7em-none-eabihf/release/libfreertos_rs.a -o app.elf
```

> **Safety demos:** `tests/stack_guard_guest.c` demonstrates `freertos-rs` catching a stack overflow *before* context-switch corruption (`virtmcu-scenario-stack-guard.usda`), and `tests/stale_handle_guest.c` demonstrates `GenHandle` `(slot, gen)` rejecting a deleted `TaskHandle_t` after slot reuse without corrupting the live task (`freertos_rs_stale_handle`).

---

## Two Application Tracks: Native Rust (`examples/`) vs. C-ABI Drop-In (`tests/`)

`freertos-rs` supports two ways to write firmware:

| Track | Directory | Linked Artifact | Who It Is For | Examples |
| --- | --- | --- | --- | --- |
| **Native `#![no_std]` Rust** | `examples/*.rs` | `libfreertos_rs*.rlib` (`crate_type = "rlib"`) | New Rust firmware using `freertos_rs` directly (`with_kernel`, `GenHandle`, `queue_send_blocking`, `vPortConfigureSysTick`) with Rust vector tables & MMIO drivers | [`examples/gd32w515_lcd_demo.rs`](examples/gd32w515_lcd_demo.rs), [`examples/task_demo.rs`](examples/task_demo.rs), [`examples/sync_demo.rs`](examples/sync_demo.rs), [`examples/queue_demo.rs`](examples/queue_demo.rs), [`examples/timer_demo.rs`](examples/timer_demo.rs), [`examples/event_groups_demo.rs`](examples/event_groups_demo.rs) |
| **C-ABI Drop-In Guests** | `tests/*_rs_guest.c` | `libfreertos_rs*.a` (`crate_type = "staticlib"`) + `include/*.h` | Existing C FreeRTOS applications (or vendor BSP/HAL code) swapped onto `freertos-rs` at link time with zero C source changes | [`tests/gd32w515_rs_guest.c`](tests/gd32w515_rs_guest.c), [`tests/nrf52840_rs_guest.c`](tests/nrf52840_rs_guest.c), [`tests/nrf9160_rs_guest.c`](tests/nrf9160_rs_guest.c), [`tests/stm32f030_rs_guest.c`](tests/stm32f030_rs_guest.c), [`tests/esp32c6_rs_guest.c`](tests/esp32c6_rs_guest.c) |

### Running the GD32W515 + ST7735S LCD Board Demos (C vs. Rust)

Both tracks drive the same `gigadevice/gd32w515` Cortex-M33 SoC wired to a `sitronix-st7735s` SPI LCD (`tests/fixtures/worlds/gd32w515_eval_lcd.usda`) and verify bit-identical `×2` execution, `TaskA`/`TaskB` preemption, and `RDDID`/`RDDST`/`RAMRD` pixel readback:

```bash
# Pure-Rust #![no_std] board demo (examples/gd32w515_lcd_demo.rs)
bazel test //tests/native_integration/tests/transport:freertos_rs_gd32w515_lcd_rust --test_output=errors

# C-ABI drop-in board demo (tests/gd32w515_rs_guest.c)
bazel test //tests/native_integration/tests/transport:freertos_rs_gd32w515_lcd --test_output=errors
```

### Building & Flashing to Hardware (`GD32W515` + `ST7735S`)

**1. Build the `.elf` and `.bin`**

Inside the `virtmcu` Bazel workspace:

```bash
# Build the pure-Rust board ELF (or :freertos_rs_gd32w515_lcd_elf for the C-ABI version)
bazel build //examples/freertos-rs:freertos_rs_gd32w515_lcd_rust_elf

# Optional: convert ELF to raw binary for DFU/UART bootloaders
llvm-objcopy -O binary \
  bazel-bin/examples/freertos-rs/freertos_rs_gd32w515_lcd_rust.elf \
  freertos_rs_gd32w515_lcd_rust.bin
```

In the standalone `freertos-rs` repo (exported via `export.py`), build `libfreertos_rs.rlib` with the Cortex-M33 port flag and link against `tests/gd32w515.ld`:

```bash
RUSTFLAGS="--cfg freertos_rs_cm33 --cfg freertos_rs_panic_handler" \
  cargo build --release --target thumbv8m.main-none-eabihf

rustc --edition 2024 --crate-type staticlib --target thumbv8m.main-none-eabihf \
  -C panic=abort -C opt-level=z \
  --extern freertos_rs=target/thumbv8m.main-none-eabihf/release/libfreertos_rs.rlib \
  examples/gd32w515_lcd_demo.rs -o libgd32w515_lcd_demo.a

clang --target=arm-none-eabi -mcpu=cortex-m33 -mthumb -mfloat-abi=softfp -mfpu=fpv5-sp-d16 \
  -Os -nostdlib -fuse-ld=lld -Ttests/gd32w515.ld \
  -Wl,--gc-sections -Wl,--undefined=VECTORS -Wl,--entry=Reset_Handler \
  libgd32w515_lcd_demo.a -o freertos_rs_gd32w515_lcd_rust.elf
```

**2. Flash to the board (SWD)**

On macOS, install the bare-metal linker and flasher first (`Apple clang` lacks `lld`/`llvm-objcopy`):

```bash
brew install llvm lld probe-rs-tools
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
```

`probe-rs` does not ship `GD32W515` built-in; generate `GD32W51x_Series.yaml` from GigaDevice's CMSIS-Pack (`GigaDevice.GD32W51x_DFP`) using `target-gen`:

```bash
cargo install target-gen
curl -fSL -o GD32W51x.pack "https://gd32mcu.com/data/documents/pack/GigaDevice.GD32W51x_DFP.1.0.3.pack"
target-gen pack GD32W51x.pack gd32w51x_targets/

# Using probe-rs (CMSIS-DAP / GD-Link / J-Link / ST-Link)
probe-rs download --chip-description-path gd32w51x_targets/GD32W51x_Series.yaml \
  --chip GD32W515PIQ6 --verify freertos_rs_gd32w515_lcd_rust.elf
probe-rs reset --chip-description-path gd32w51x_targets/GD32W51x_Series.yaml \
  --chip GD32W515PIQ6

# Or using OpenOCD
openocd -f interface/cmsis-dap.cfg -f target/gd32w515.cfg \
  -c "program freertos_rs_gd32w515_lcd_rust.elf verify reset exit"
```

> **VirtMCU vs. physical silicon:** [`examples/gd32w515_lcd_demo.rs`](examples/gd32w515_lcd_demo.rs) and [`tests/gd32w515_rs_guest.c`](tests/gd32w515_rs_guest.c) target the VirtMCU QEMU model, which models `RCU`, `GPIOA/B`, `SPI0`, and `USART0` at a fixed 25 MHz clock with Flash at `0x00000000` and without requiring PLL/flash wait-states, GPIO alternate-function (`AFSEL`) muxing, `USART0_BAUD` programming, or millisecond `ST7735S` hardware reset/sleep-out delays. On physical `GD32W515` silicon:
> - Link with `FLASH ORIGIN = 0x08000000` (instead of `0x00000000` in [`tests/gd32w515.ld`](tests/gd32w515.ld)).
> - Use read-modify-write on `RCU_AHB1EN` (to keep `SRAM0EN..SRAM3EN` bits `16..19` enabled) and `GPIOA_CTL` (to keep `PA13`/`PA14` in `SWD` mode; if locked out, recover with `--connect-under-reset`).
> - See [`examples/gd32w515_xd_st7735s_demo.rs`](examples/gd32w515_xd_st7735s_demo.rs) for physical `GD-xD-W515-EVAL` `SPI0` `AF5` pinmux and `ST7735S` init timings (`BLK`/`RES` pins vary by board revision).

### EFR32xG21 / EFR32MG21 WSTK + Sharp LS013B7DH03 Memory LCD Demo

[`examples/efr32mg21_lcd_demo.rs`](examples/efr32mg21_lcd_demo.rs) is a pure-Rust `#![no_std]` FreeRTOS application for the Silicon Labs **EFR32xG21/MG21 WSTK (`BRD4001A`)** with the **Sharp `LS013B7DH03` 128×128 1bpp SPI Memory LCD**:
- `task_a` renders a `"VirtMCU"` banner over `USART0` synchronous SPI (`CTRL.SYNC=1`, LSB-first `CTRL.MSBF=0`, `PA00` = `DISP`, `PC03` = active-high `SCS`).
- `task_b` pulses `PD04` (`EXTCOMIN`) to invert VCOM polarity and logs `SysTick`/`PendSV` task switches on `USART1`.

**1. Build the ELF and run the VirtMCU simulation test**

```bash
bazel build //examples/freertos-rs:freertos_rs_efr32mg21_lcd_elf
bazel test //tests/native_integration/tests/transport:freertos_rs_efr32mg21_lcd --test_output=errors
```

**2. Build & Flash to the WSTK (`BRD4001A` + `BRD4180A` J-Link / Simplicity Commander)**

For physical WSTK hardware, use [`examples/efr32mg21_wstk_hw_demo.rs`](examples/efr32mg21_wstk_hw_demo.rs) (which adds `GPIO_USART0_ROUTE*` pin routing to `PC02`/`PC00`, `USART0_CLKDIV = 0x1000`, `PD04` `DISP_ENABLE`, and software VCOM inversion):

```bash
# Standalone build (with freertos_rs rlib built for thumbv8m.main-none-eabihf)
RUSTFLAGS="--cfg freertos_rs_cm33 --cfg freertos_rs_panic_handler" \
  cargo build --release --target thumbv8m.main-none-eabihf

rustc --edition 2024 --crate-type staticlib --target thumbv8m.main-none-eabihf \
  -C panic=abort -C opt-level=z \
  --extern freertos_rs=target/thumbv8m.main-none-eabihf/release/libfreertos_rs.rlib \
  examples/efr32mg21_wstk_hw_demo.rs -o libefr32mg21_wstk_hw_demo.a

clang --target=arm-none-eabi -mcpu=cortex-m33 -mthumb -mfloat-abi=softfp -mfpu=fpv5-sp-d16 \
  -Os -nostdlib -fuse-ld=lld -Ttests/efr32mg21.ld \
  -Wl,--gc-sections -Wl,--undefined=VECTORS -Wl,--entry=Reset_Handler \
  libefr32mg21_wstk_hw_demo.a -o freertos_rs_efr32mg21_wstk_hw.elf

# Flash with probe-rs over the onboard J-Link (note: omit the IM32 suffix):
probe-rs download --chip EFR32MG21A020F1024 --verify freertos_rs_efr32mg21_wstk_hw.elf
probe-rs reset --chip EFR32MG21A020F1024

# Or flash the Bazel ELF directly with Simplicity Commander:
commander flash bazel-bin/examples/freertos-rs/freertos_rs_efr32mg21_lcd.elf --device EFR32MG21A020F1024IM32
```

> **VirtMCU vs. physical silicon:** On physical WSTK silicon, also configure `GPIO.USARTROUTE[0]` pin routing (`MOSI`/`CLK` to the expansion header), `USART0.CLKDIV` for <= 1.1 MHz `LS013B7DH03` SCLK, `USART1` baud rate (`VCOM` UART), and `GPIO.PC03`/`PD04`/`PA00` slew/drive modes matching your radio board (`BRD4180A`/`BRD4181A`).

---

## Footprint Comparison (`llvm-size` vs. Upstream C FreeRTOS)

Measured with `llvm-size` on the parity guest ELFs (`-Os`, `-Wl,--gc-sections`, LTO enabled on `freertos-rs`):

| Target | Kernel | `.text` (B) | `.data` (B) | `.bss` (B) | Flash (`text+data`) | RAM (`data+bss`) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| **nRF52840** (Cortex-M4) | Upstream C FreeRTOS (`heap_4.c`) | 4,568 | 4 | 16,684 | 4,572 B | 16,688 B |
| **nRF52840** (Cortex-M4) | **`freertos-rs`** (`libfreertos_rs.a`) | 10,188 | 13,216 | 17,944 | 23,404 B | 31,160 B |
| **ESP32-C6** (RV32IMAC) | Upstream C FreeRTOS (`heap_4.c`) | 2,950 | 0 | 33,060 | 2,950 B | 33,060 B |
| **ESP32-C6** (RV32IMAC) | **`freertos-rs`** (`libfreertos_rs.a`) | 8,704 | 13,216 | 17,936 | 21,920 B | 31,152 B |

*Why `.data` is 13,216 B in `freertos-rs`:* kernel task/queue/timer arenas and generational handle tables are statically allocated in `.data` rather than `heap_4.c` dynamic memory, eliminating dynamic kernel allocation and use-after-free by construction.

---

## Context-Switch Cycle Benchmark (`DWT->CYCCNT` & `mcycle`)

Measured deterministically in VirtMCU (`-icount shift=3`, `×2` bit-identical runs) over 100 `taskYIELD()` round-trips (200 context switches) in `tests/cycle_bench_guest.c`:

| Target | Counter | Upstream C FreeRTOS | `freertos-rs` |
| --- | --- | ---: | ---: |
| **nRF52840** (Cortex-M4) | `DWT->CYCCNT` | 66 cycles/switch (13,203 total) | 503 cycles/switch (100,703 total) |
| **ESP32-C6** (RV32IMAC) | `mcycle` | 928 cycles/switch (185,608 total) | 3,680 cycles/switch (736,008 total) |

*Why `freertos-rs` takes more cycles per switch:* every context switch validates the outgoing task's stack-overflow guard canary and traverses `#![forbid(unsafe_code)]` index-based ready lists with checked arithmetic instead of raw C pointer links.

---

## Safety & Verification Boundary

All core kernel logic is `#![forbid(unsafe_code)]`; `unsafe` is isolated to the C-ABI FFI shim, architecture port context-switch/CSR/NVIC code, and verification harnesses (`Cargo.toml` also denies `unsafe_op_in_unsafe_fn`, `clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::indexing_slicing`, `clippy::arithmetic_side_effects`, `clippy::unwrap_used`, and `clippy::panic`):

| Layer | Files | LOC | `#![forbid(unsafe_code)]` | `unsafe` tokens | What is checked |
| --- | --- | ---: | :---: | ---: | --- |
| **Kernel Core** | `kernel.rs`, `list.rs`, `queue.rs`, `heap.rs`, `timers.rs` | 2,753 | Yes | 0 | Rust type system + strict clippy + Verus/Kani invariants |
| **Safe Wrappers** | `lib.rs`, `event_groups.rs`, `port/mod.rs` | 163 | No | 0 | Zero `unsafe` tokens; Rust API surface |
| **FFI & Port Boundary** | `ffi.rs`, `sync.rs`, `types.rs`, `port/cortex_m4.rs`, `port/riscv32.rs` | 2,099 | No | 166 | C-ABI out-pointers, PendSV/SysTick/CLINT/MEIE context switch |
| **Verification Harnesses** | `verify.rs` | 136 | No | 4 | Kani harnesses (`--features kani`) |
| **Total (`src/`)** | **14 files** | **5,151** | **53.4% forbid** | **170** | **100% of kernel core is `unsafe`-free** |

### What Kani & Verus Prove

* **Kani (`src/verify.rs`):**
  * `verify_gen_handle_roundtrip_and_invalid_rejected` — `(slot, generation)` packing/unpacking roundtrip and rejection of zero-generation / zero raw handles.
  * `verify_heap_alloc_free_no_overlap_and_bounds` — `KernelHeap` allocations stay within `HEAP_U64_WORDS`, never overlap, and reject double-free.
  * `verify_queue_ring_bounds_and_fifo` — queue ring-buffer `head`/`tail`/`len` stay bounded by `capacity` and drain cleanly in FIFO order.
  * `verify_index_list_push_remove_bounded` — intrusive `IndexList` FIFO ordering without pointer aliasing.
  * `verify_ffi_pointer_helpers_null_safe` — `write_out_ptr` and `cstr_bytes` safely handle null pointers without UB.
* **Verus (`verus/kernel_invariants.rs`):**
  * Unbounded `nat` deductive proofs for handle packing (`lemma_handle_roundtrip`), ring-buffer push/pop preservation (`lemma_ring_push_preserves_invariant`, `lemma_ring_pop_preserves_invariant`), and heap block-split word conservation (`lemma_heap_split_conserves_words`).

---

## Running Verification Locally

### Standard Checks
```bash
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
```

### Kani & Verus (Native or via `docker/Dockerfile.verify`)
```bash
# Fast Kani PR harnesses (same set as .github/workflows/freertos-rs-ci.yml)
cargo kani --features kani \
  --harness verify_gen_handle_roundtrip_and_invalid_rejected \
  --harness verify_ffi_pointer_helpers_null_safe \
  --harness verify_index_list_push_remove_bounded \
  --default-unwind 4

# Full Kani suite (nightly depth)
cargo kani --features kani --default-unwind 16

# Verus deductive invariants
verus verus/kernel_invariants.rs
```

### Testing Matrix & What Failures Mean

Every change is verified across four layers — from fast kernel unit tests up to deterministic multi-node simulation:

| Layer | How It Runs | What It Verifies | What a Failure Means |
| --- | --- | --- | --- |
| **1. Kernel Unit Tests** | `bazel test //examples/freertos-rs:freertos_rs_test` (or `cargo test`) | Scheduler priority queues, `GenHandle` generation checks, `KernelHeap` alloc/free, ring-buffer queues, timers, and event groups | Logic bug or broken invariant inside `src/` kernel modules |
| **2. Single-Board MCU + Peripheral Integration** | `bazel test //tests/native_integration/tests/transport:freertos_rs_*` (e.g. `freertos_rs_gd32w515_lcd_rust`, `freertos_rs_gd32w515_lcd`) | Real compiled firmware ELF booting in VirtMCU QEMU, `SysTick`/`PendSV` context switches, MMIO register drivers, and external sensor/LCD readback | Architecture port bug (vector table, `SVC`/`PendSV`/`SysTick`), MMIO/pin wiring mismatch, or non-preempting tasks |
| **3. Determinism & Anti-Vacuous Knockout** | Built into integration tests (`uart_1 == uart_2`) + `tools/ci/prove_red.sh` | Same USDA + ELF + seed produces **bit-identical** UART/state across `×2` runs, and breaking a wire/driver actually turns the test RED | Non-deterministic timer/IRQ/host timing leak, or a vacuous test that passes even when hardware is disconnected |
| **4. Multi-Node PDES & Formal Proofs** | `.github/workflows/freertos-rs-ci.yml` (`virtmcu-nrf52840-*`, `kani-fast-pr`, `verus`) | Multi-node IEEE 802.15.4 / UART relay topologies, stack-guard / stale-handle safety demos, and bounded/unbounded safety proofs | Cross-node timing/packet-barrier regression, or violation of memory-safety / bounds invariants in `src/verify.rs` or `verus/` |

Or run everything in the pinned verification container (`docker/Dockerfile.verify` — Rust 1.86 + Kani 0.61.0 + Verus 0.2025.04.12):

```bash
docker build -f docker/Dockerfile.verify -t freertos-rs-verify .
docker run --rm -v "$PWD:/src" freertos-rs-verify
```

---

## VirtMCU Multi-Board & Hardware Simulation Scenarios

Every multi-node and peripheral demo below runs inside [VirtMCU](https://github.com/RefractSystems/virtmcu)'s deterministic PDES coordinator (`QEMU` + cycle-accurate peripheral models). Each test asserts **×2 bit-identical determinism**, **captured PDES bus frames** (`frame_validate`) with **link conservation accounting** (`TX == RX`, zero uncounted drops), and **anti-vacuous knockout** (`tools/ci/prove_red.sh` — breaking the wire, peripheral, or port turns the test RED).

### 1. NXP S32K344 (Rust) ↔ S32G274A (C) — FlexCAN, Ethernet & UART Ping-Pong

These three paired demos prove **1:1 C-ABI + native Rust interoperability** across two distinct Cortex-M7 automotive SoCs (`nxp/s32k344` @ 160 MHz and `nxp/s32g274a` @ 400 MHz) over real hardware buses:

| Bus | Node 0 (S32K344) | Node 1 (S32G274A) | Why We Test It | Test Target |
| --- | --- | --- | --- | --- |
| **FlexCAN** (`sim/can/0`) | Pure-Rust (`examples/s32k344_can_ping_demo.rs`) | C-ABI (`tests/s32g274a_can_pong_guest.c`) | Verifies FlexCAN MB0/MB1 TX/RX + `xQueueSendFromISR` across Rust/C boundaries | `//tests/native_integration/tests/transport:freertos_rs_s32k344_s32g274a_can` |
| **Ethernet** (`sim_eth_0`) | Pure-Rust GMAC (`examples/s32k344_eth_ping_demo.rs`) | C-ABI PFE (`tests/s32g274a_eth_pong_guest.c`) | Verifies DMA ring descriptors, L2 MAC frame parsing, and PDES Ethernet wire conservation | `//tests/native_integration/tests/transport:freertos_rs_s32k344_s32g274a_eth` |
| **UART** (`sim_uart_0`) | C-ABI LPUART1 (`tests/s32k344_uart_ping_guest.c`) | Pure-Rust LINFLEXD1 (`examples/s32g274a_uart_pong_demo.rs`) | Verifies reversed Rust/C roles and LPUART ↔ LINFLEXD PDES framing | `//tests/native_integration/tests/transport:freertos_rs_s32k344_s32g274a_uart` |

| FlexCAN Ping-Pong (`freertos_s32k344_s32g274a_can`) | Ethernet Ping-Pong (`freertos_s32k344_s32g274a_eth`) | UART Ping-Pong (`freertos_s32k344_s32g274a_uart`) |
| :---: | :---: | :---: |
| ![S32K344 Rust to S32G274A C FlexCAN 3D Scene](docs/images/freertos_s32k344_s32g274a_can.webp) | ![S32K344 Rust to S32G274A C Ethernet 3D Scene](docs/images/freertos_s32k344_s32g274a_eth.webp) | ![S32K344 C to S32G274A Rust UART 3D Scene](docs/images/freertos_s32k344_s32g274a_uart.webp) |

### 2. Cross-Vendor & Cross-ISA Multi-Node Scenarios

| Scenario | Topology | Why We Test It | Test Target / Workflow |
| --- | --- | --- | --- |
| **Cross-Vendor CAN** (`freertos_s32k344_esp32c6_can`) | NXP S32K344 (ARM Cortex-M7 FlexCAN) ↔ Espressif ESP32-C6 (RISC-V RV32IMAC TWAI) | Proves kernel + ISR-to-task queue handoff across **different CPU architectures and CAN IP blocks** | `//tests/native_integration/tests/transport:freertos_rs_can_pair` |
| **3-Node 802.15.4 Relay** (`virtmcu-scenario-3node-relay.usda`) | Nordic nRF52840 (`sender` C → `relay_rs` Rust → `sink` C) | Proves drop-in C-ABI parity in a **3-node wireless mesh** under PDES quantum barriers | `.github/workflows/freertos-rs-ci.yml` (`virtmcu-nrf52840-3node-relay`) |
| **Cross-Arch 802.15.4** (`virtmcu-scenario-cross-arch.usda`) | Nordic nRF52840 (ARM Cortex-M4F) ↔ Espressif ESP32-C6 (RISC-V RV32IMAC) | Proves mixed ARM + RISC-V IEEE 802.15.4 packet exchange running `libfreertos_rs.a` | `.github/workflows/freertos-rs-ci.yml` (`virtmcu-cross-arch`) |

| Cross-Vendor CAN: S32K344 (ARM) ↔ ESP32-C6 (RISC-V) | 3-Node nRF52840 802.15.4 Relay | Cross-Arch 802.15.4: nRF52840 (ARM) ↔ ESP32-C6 (RISC-V) |
| :---: | :---: | :---: |
| ![S32K344 FlexCAN to ESP32-C6 TWAI 3D Scene](docs/images/freertos_s32k344_esp32c6_can.webp) | ![3-Node nRF52840 Relay 3D Scene](docs/images/nrf52840_3node_line.webp) | ![nRF52840 to ESP32-C6 Cross-Arch 3D Scene](docs/images/multivendor_nrf52840_esp32c6_freertos.webp) |

### 3. Single-Board Hardware & SPI Display Demos

| Board + Display | World USDA | Why We Test It | Test Target |
| --- | --- | --- | --- |
| **GD32W515-EVAL + Sitronix ST7735S** (80×160 RGB IPS SPI LCD) | `tests/fixtures/worlds/gd32w515_eval_lcd.usda` | Verifies Cortex-M33 `vPortConfigureSysTick`, SPI hardware NSS/DCX GPIO wiring, and `RAMRD`/`RDDID` pixel readback in both Rust and C | `//tests/native_integration/tests/transport:freertos_rs_gd32w515_lcd_rust` |
| **EFR32MG21 + Sharp LS013B7DH03** (128×128 SPI Memory LCD) | `tests/fixtures/worlds/efr32mg21_wstk_lcd.usda` | Verifies `efr32-usart` synchronous SPI master (`CTRL.MSBF`), 64-line `efr32-gpio`, and `DisplayFrame` framebuffer output rendering `VirtMCU` | `//tests/native_integration/tests/transport:freertos_rs_efr32mg21_lcd` |

| GD32W515-EVAL + ST7735S SPI LCD | EFR32MG21 + Sharp LS013B7DH03 Memory LCD |
| :---: | :---: |
| ![GD32W515 ST7735S LCD 3D Scene](docs/images/gd32w515_eval_lcd.webp) | ![EFR32MG21 Sharp Memory LCD 3D Scene](docs/images/efr32mg21_wstk_lcd.webp) |

### 4. Standalone Parity & Safety Scenarios

`.github/workflows/freertos-rs-ci.yml` also stages `scripts/build_demos.sh` and runs:
* `virtmcu-scenario.usda` — nRF52840 parity against upstream C FreeRTOS
* `virtmcu-scenario-stack-guard.usda` — pre-switch stack-overflow detection
* `virtmcu-scenario-esp32c6.usda` — ESP32-C6 (RV32IMAC) parity

---

## Supported Targets & Multi-Architecture Matrix

| Vendor | SoC / MCU | ISA / Target | Clock | `freertos-rs` Port |
| --- | --- | --- | ---: | --- |
| **GigaDevice** | GD32W515 | ARM Cortex-M33 (`thumbv8m.main-none-eabihf`) | 25 MHz | `cortex_m33.rs` (`vPortConfigureSysTick`) |
| **Nordic** | nRF9160 / nRF54L15 | ARM Cortex-M33 (`thumbv8m.main-none-eabihf`) | 64 MHz | `cortex_m33.rs` |
| **Silicon Labs** | EFR32MG21 | ARM Cortex-M33 (`thumbv8m.main-none-eabihf`) | 38.4 MHz | `cortex_m33.rs` (`vPortConfigureSysTick`) |
| **Nordic** | nRF52840 | ARM Cortex-M4F (`thumbv7em-none-eabihf`) | 64 MHz | `cortex_m4.rs` |
| **ST** | STM32F405 | ARM Cortex-M4F (`thumbv7em-none-eabihf`) | 16 MHz | `cortex_m4.rs` (`vPortConfigureSysTick`) |
| **NXP** | S32K344 | ARM Cortex-M7 (`thumbv7em-none-eabihf`) | 160 MHz | `cortex_m4.rs` (`vPortConfigureSysTick`) |
| **NXP** | S32G274A | ARM Cortex-M7 (`thumbv7em-none-eabihf`) | 400 MHz | `cortex_m4.rs` (`vPortConfigureSysTick`) |
| **ST** | STM32F030 | ARM Cortex-M0+ (`thumbv6m-none-eabi`) | 48 MHz | `cortex_m0.rs` |
| **Espressif** | ESP32-C6 | RISC-V RV32IMAC (`riscv32imac-unknown-none-elf`) | 16 MHz | `riscv32.rs` |

---

## License

Dual-licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
