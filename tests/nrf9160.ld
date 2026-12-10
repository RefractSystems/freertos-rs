/* nRF9160 FreeRTOS firmware: FLASH @ 0x0 (1 MiB), SRAM @ 0x20000000 (248 KiB) */
ENTRY(Reset_Handler)

MEMORY {
    FLASH (rx)  : ORIGIN = 0x00000000, LENGTH = 0x100000
    SRAM (rwx)  : ORIGIN = 0x20000000, LENGTH = 0x3E000
}

SECTIONS {
    .text : {
        KEEP(*(.vectors))
        *(.text*)
        *(.rodata*)
    } > FLASH

    .noinit (NOLOAD) : {
        *(.noinit*)
    } > SRAM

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
