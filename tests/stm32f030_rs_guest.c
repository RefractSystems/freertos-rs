#include "FreeRTOS.h"
#include "task.h"

#include <stddef.h>
#include <stdint.h>

#define USART1_BASE 0x40013800u
#define USART1_CR1 (USART1_BASE + 0x00u)
#define USART1_CR3 (USART1_BASE + 0x08u)
#define USART1_TDR (USART1_BASE + 0x28u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static void usart1_init(void) {
  mmio_write(USART1_CR3, 8u);  /* HDSEL = 1 << 3 */
  mmio_write(USART1_CR1, 13u); /* UE | RE | TE */
}

static void usart1_puts_atomic(const char *s) {
  taskENTER_CRITICAL();
  while (*s != '\0') {
    mmio_write(USART1_TDR, (uint32_t)(uint8_t)*s++);
  }
  taskEXIT_CRITICAL();
}

static void task_a(void *arg) {
  (void)arg;
  for (int i = 0; i < 4; ++i) {
    usart1_puts_atomic("STM32F030_TASK_A\n");
    vTaskDelay(2);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (int i = 0; i < 4; ++i) {
    usart1_puts_atomic("STM32F030_TASK_B\n");
    vTaskDelay(2);
  }
  usart1_puts_atomic("STM32F030_PARITY_OK\n");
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

static void default_handler(void) {
  for (;;) {
  }
}

int main(void) {
  usart1_init();
  vPortConfigureSysTick(48000000u, 1000u);
  usart1_puts_atomic("STM32F030_CM0P_BOOT\n");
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
    [3] = default_handler,
    [11] = SVC_Handler,
    [14] = PendSV_Handler,
    [15] = SysTick_Handler,
};
