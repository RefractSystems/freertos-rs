#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>
#include <string.h>

#define CLOCK_BASE 0x40000000u
#define CLOCK_TASKS_HFCLKSTART (CLOCK_BASE + 0x000u)
#define CLOCK_EVENTS_HFCLKSTARTED (CLOCK_BASE + 0x100u)

#define UARTE0_BASE 0x40002000u
#define UARTE_TASKS_STARTTX (UARTE0_BASE + 0x008u)
#define UARTE_EVENTS_ENDTX (UARTE0_BASE + 0x120u)
#define UARTE_PSEL_TXD (UARTE0_BASE + 0x508u)
#define UARTE_PSEL_RXD (UARTE0_BASE + 0x50Cu)
#define UARTE_BAUDRATE (UARTE0_BASE + 0x524u)
#define UARTE_CONFIG (UARTE0_BASE + 0x56Cu)
#define UARTE_ENABLE (UARTE0_BASE + 0x500u)
#define UARTE_TXD_PTR (UARTE0_BASE + 0x544u)
#define UARTE_TXD_MAXCNT (UARTE0_BASE + 0x548u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void clock_init(void) {
  mmio_write(CLOCK_TASKS_HFCLKSTART, 1);
  while (mmio_read(CLOCK_EVENTS_HFCLKSTARTED) == 0) {
    __asm volatile("nop");
  }
}

static void uart_init(void) {
  mmio_write(UARTE_ENABLE, 0);
  mmio_write(UARTE_PSEL_TXD, 9);
  mmio_write(UARTE_PSEL_RXD, 11);
  mmio_write(UARTE_BAUDRATE, 0x01D7E400u);
  mmio_write(UARTE_CONFIG, 0);
  mmio_write(UARTE_ENABLE, 8);
}

static void uart_write_direct(const char *str) {
  size_t len = strlen(str);
  if (len == 0) {
    return;
  }
  mmio_write(UARTE_TXD_PTR, (uint32_t)(uintptr_t)str);
  mmio_write(UARTE_TXD_MAXCNT, (uint32_t)len);
  mmio_write(UARTE_TASKS_STARTTX, 1);
  while (mmio_read(UARTE_EVENTS_ENDTX) == 0) {
    __asm volatile("nop");
  }
  mmio_write(UARTE_EVENTS_ENDTX, 0);
}

static StackType_t static_ok_stack[256] __attribute__((aligned(8)));
static StaticTask_t static_ok_tcb;

static volatile StackType_t overflow_stack[256] __attribute__((aligned(8)));
static StaticTask_t overflow_tcb;

static void uart_write_hex(uint32_t v) {
  static const char hex[] = "0123456789ABCDEF";
  char buf[11];
  buf[0] = '0';
  buf[1] = 'x';
  for (int i = 0; i < 8; i++) {
    buf[2 + i] = hex[(v >> ((7 - i) * 4)) & 0xF];
  }
  buf[10] = '\0';
  uart_write_direct(buf);
}

void vApplicationStackOverflowHook(TaskHandle_t xTask, char *pcTaskName) {
  (void)xTask;
  (void)pcTaskName;
  uart_write_direct("STACK_OVERFLOW_CAUGHT\n");
  for (;;) {
    __asm volatile("wfi");
  }
}

static void static_ok_task(void *arg) {
  (void)arg;
  taskENTER_CRITICAL();
  uart_write_direct("STATIC_OK\n");
  taskEXIT_CRITICAL();
  vTaskDelay(2);
  for (;;) {
    taskYIELD();
  }
}

static void overflow_task(void *arg) {
  (void)arg;
  taskENTER_CRITICAL();
  uart_write_direct("OVERFLOW_START\n");
  taskEXIT_CRITICAL();
  /* Overwrite STACK_CANARY at stack_base before yielding into PendSV. */
  overflow_stack[0] = 0x11111111u;
  taskYIELD();
  taskENTER_CRITICAL();
  uart_write_direct("AFTER_OVERFLOW\n");
  taskEXIT_CRITICAL();
  for (;;) {
    __asm volatile("wfi");
  }
}

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  memcpy(__data_start__, __data_load__,
         (size_t)((uintptr_t)__data_end__ - (uintptr_t)__data_start__));
  memset(__bss_start__, 0,
         (size_t)((uintptr_t)__bss_end__ - (uintptr_t)__bss_start__));

  clock_init();
  uart_init();

  xTaskCreateStatic(static_ok_task, "STAT", 256, NULL, 2, static_ok_stack,
                    &static_ok_tcb);
  xTaskCreateStatic(overflow_task, "OVFL", 256, NULL, 1,
                    (StackType_t *)(uintptr_t)overflow_stack, &overflow_tcb);
  vTaskStartScheduler();
  for (;;) {
    __asm volatile("wfi");
  }
}

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

static void Default_Handler(void) {
  for (;;) {
    __asm volatile("wfi");
  }
}

__attribute__((section(".vectors"), used))
const uint32_t vectors[16] = {
    0x20040000u,
    (uint32_t)(uintptr_t)Reset_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    0,
    0,
    0,
    0,
    (uint32_t)(uintptr_t)SVC_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    0,
    (uint32_t)(uintptr_t)PendSV_Handler,
    (uint32_t)(uintptr_t)SysTick_Handler,
};
