/* EFR32MG21 FreeRTOS firmware: FLASH text/vectors @ 0x0, SRAM @ 0x20000000 */
ENTRY(Reset_Handler)

MEMORY {
    FLASH (rx)  : ORIGIN = 0x00000000, LENGTH = 1024K
    SRAM (rwx)  : ORIGIN = 0x20000000, LENGTH = 96K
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
