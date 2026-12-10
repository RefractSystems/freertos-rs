/* STM32F030 Cortex-M0+ FreeRTOS guest linker script: Flash @ 0x00000000 (64K), SRAM @ 0x20000000 (32K) */
ENTRY(Reset_Handler)

MEMORY {
    FLASH (rx)  : ORIGIN = 0x00000000, LENGTH = 64K
    SRAM  (rwx) : ORIGIN = 0x20000000, LENGTH = 32K
}

SECTIONS {
    .vectors 0x00000000 : {
        KEEP(*(.vectors))
    } > FLASH

    .text : {
        *(.text*)
        *(.rodata*)
    } > FLASH

    .data : {
        __data_start = .;
        *(.data*)
        __data_end = .;
    } > SRAM AT > FLASH
    __data_load = LOADADDR(.data);

    .bss : {
        __bss_start = .;
        *(.bss*)
        *(COMMON)
        __bss_end = .;
    } > SRAM
}

__stack_top = ORIGIN(SRAM) + LENGTH(SRAM);
