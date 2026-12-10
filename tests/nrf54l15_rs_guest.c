#include "FreeRTOS.h"
#include "task.h"

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define UARTE00_BASE 0x4004A000u
#define UARTE_TASKS_DMA_TX_START (UARTE00_BASE + 0x050u)
#define UARTE_EVENTS_DMA_TX_END (UARTE00_BASE + 0x168u)
#define UARTE_ENABLE (UARTE00_BASE + 0x500u)
#define UARTE_DMA_TX_PTR (UARTE00_BASE + 0x73Cu)
#define UARTE_DMA_TX_MAXCNT (UARTE00_BASE + 0x740u)

#define SCB_CFSR 0xE000ED28u
#define CFSR_STKOF (1u << 20)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void uart_init(void) { mmio_write(UARTE_ENABLE, 8u); }

static void uart_puts_raw(const char *str) {
  size_t len = strlen(str);
  if (len == 0u) {
    return;
  }
  mmio_write(UARTE_DMA_TX_PTR, (uint32_t)(uintptr_t)str);
  mmio_write(UARTE_DMA_TX_MAXCNT, (uint32_t)len);
  mmio_write(UARTE_TASKS_DMA_TX_START, 1u);
  while (mmio_read(UARTE_EVENTS_DMA_TX_END) == 0u) {
    __asm volatile("nop");
  }
  mmio_write(UARTE_EVENTS_DMA_TX_END, 0u);
}

static void uart_puts_atomic(const char *str) {
  taskENTER_CRITICAL();
  uart_puts_raw(str);
  taskEXIT_CRITICAL();
}

static volatile int g_a_count = 0;
static volatile int g_b_count = 0;

__attribute__((noinline)) static uint32_t overflow_stack(uint32_t depth) {
  volatile uint8_t buf[128];
  buf[0] = (uint8_t)depth;
  buf[127] = (uint8_t)(depth ^ 0x5Au);
  if (depth < 64u) {
    return buf[0] + overflow_stack(depth + 1u);
  }
  return buf[127];
}

static void task_a(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    uart_puts_atomic("TASK_A\n");
    g_a_count = i + 1;
    vTaskDelay(2);
  }
  while (g_b_count < 3) {
    vTaskDelay(1);
  }
  (void)overflow_stack(0u);
  uart_puts_atomic("OVERFLOW_ESCAPED\n");
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    uart_puts_atomic("TASK_B\n");
    g_b_count = i + 1;
    vTaskDelay(2);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

extern uint32_t __stack_top;
extern uint32_t __data_load[], __data_start[], __data_end[], __bss_start[],
    __bss_end[];

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

static void handle_fault(void) {
  uint32_t cfsr = mmio_read(SCB_CFSR);
  if ((cfsr & CFSR_STKOF) != 0u) {
    uart_puts_raw("PSPLIM_STACK_OVERFLOW_CAUGHT\n");
  } else {
    uart_puts_raw("FAULT_OTHER\n");
  }
  for (;;) {
    __asm volatile("wfi");
  }
}

void UsageFault_Handler(void) { handle_fault(); }
void HardFault_Handler(void) { handle_fault(); }

static void default_handler(void) {
  for (;;) {
  }
}

int main(void) {
  uart_init();
  uart_puts_raw("NRF54L15_CM33_BOOT\n");
  xTaskCreate(task_a, "task_a", 128, NULL, tskIDLE_PRIORITY + 1, NULL);
  xTaskCreate(task_b, "task_b", 128, NULL, tskIDLE_PRIORITY + 1, NULL);
  vTaskStartScheduler();
  for (;;) {
  }
  return 0;
}

__attribute__((noreturn)) void Reset_Handler(void) {
  size_t data_words =
      ((uintptr_t)__data_end - (uintptr_t)__data_start) / sizeof(uint32_t);
  for (size_t i = 0; i < data_words; i++) {
    __data_start[i] = __data_load[i];
  }
  size_t bss_words =
      ((uintptr_t)__bss_end - (uintptr_t)__bss_start) / sizeof(uint32_t);
  for (size_t i = 0; i < bss_words; i++) {
    __bss_start[i] = 0;
  }
  main();
  for (;;) {
  }
}

__attribute__((section(".vectors"),
               used)) static void (*const vectors[16])(void) = {
    [0] = (void (*)(void))(&__stack_top),
    [1] = Reset_Handler,
    [2] = default_handler,
    [3] = HardFault_Handler,
    [4] = default_handler,
    [5] = default_handler,
    [6] = UsageFault_Handler,
    [7] = default_handler,
    [11] = SVC_Handler,
    [12] = default_handler,
    [14] = PendSV_Handler,
    [15] = SysTick_Handler,
};
