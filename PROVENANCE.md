# freertos-rs Guest Firmware Provenance

- `freertos-rs` kernel port (`examples/freertos-rs/src/`): Rust FreeRTOS kernel rewrite in this repository (Apache-2.0 / MIT).
- `examples/freertos-rs/tests/efr32mg21_rs_guest.c` and `examples/freertos-rs/tests/efr32mg21.ld`: first-party test firmware exercising `freertos_rs_thumbv8m` (`cortex_m33.rs`) against Silicon Labs EFR32MG21 (`CMU_NS`, `GPIO_NS`, `USART0_NS`) SVD-derived register offsets.
- `examples/freertos-rs/tests/nrf9160_rs_guest.c` and `examples/freertos-rs/tests/nrf9160.ld`: first-party test firmware exercising `freertos_rs_thumbv8m` (`cortex_m33.rs`) against Nordic nRF9160 (`UARTE0`, `GPIO_P0`) SVD-derived register offsets.
- `examples/freertos-rs/tests/gd32w515_rs_guest.c` and `examples/freertos-rs/tests/gd32w515.ld`: first-party test firmware exercising `freertos_rs_thumbv8m` (`cortex_m33.rs`) against GigaDevice GD32W515 (`RCU`, `GPIOA/B`, `SPI0`, `USART0`) and `sitronix-st7735s` LCD.
