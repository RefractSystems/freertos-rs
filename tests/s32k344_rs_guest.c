#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>
#include <string.h>

#define LPUART2_BASE 0x40330000u
#define LPUART2_STAT (LPUART2_BASE + 0x14u)
#define LPUART2_CTRL (LPUART2_BASE + 0x18u)
#define LPUART2_DATA (LPUART2_BASE + 0x1Cu)

#define LPUART_STAT_TDRE (1u << 23)
#define LPUART_CTRL_TE (1u << 19)
#define LPUART_CTRL_RE (1u << 18)

#define SYST_RVR (*(volatile uint32_t *)0xE000E014u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void lpuart2_init(void) {
  mmio_write(LPUART2_CTRL, LPUART_CTRL_TE | LPUART_CTRL_RE);
}

static inline void lpuart2_write_char(char c) {
  while ((mmio_read(LPUART2_STAT) & LPUART_STAT_TDRE) == 0) {
  }
  mmio_write(LPUART2_DATA, (uint32_t)(uint8_t)c);
}

static void lpuart2_puts(const char *str) {
  taskENTER_CRITICAL();
  while (*str) {
    lpuart2_write_char(*str++);
  }
  taskEXIT_CRITICAL();
}

static void task_a(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    lpuart2_puts("TASK_A\n");
    vTaskDelay(3);
  }
  if (SYST_RVR == 159999u) {
    lpuart2_puts("S32K344_SYSTICK_OK\n");
  }
  lpuart2_puts("S32K344_PARITY_OK\n");
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    lpuart2_puts("TASK_B\n");
    vTaskDelay(3);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  memcpy(__data_start__, __data_load__,
         (size_t)((uintptr_t)__data_end__ - (uintptr_t)__data_start__));
  memset(__bss_start__, 0,
         (size_t)((uintptr_t)__bss_end__ - (uintptr_t)__bss_start__));

  lpuart2_init();
  vPortConfigureSysTick(160000000u, 1000u);

  (void)xTaskCreate(task_a, "TASK_A", 256, NULL, 1, NULL);
  (void)xTaskCreate(task_b, "TASK_B", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
}

void Default_Handler(void) {
  for (;;) {
    __asm volatile("wfi");
  }
}

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

__attribute__((section(".vectors"))) const uint32_t vectors[16] = {
    0x20020000,
    (uint32_t)Reset_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    0,
    0,
    0,
    0,
    (uint32_t)SVC_Handler,
    (uint32_t)Default_Handler,
    0,
    (uint32_t)PendSV_Handler,
    (uint32_t)SysTick_Handler,
};
