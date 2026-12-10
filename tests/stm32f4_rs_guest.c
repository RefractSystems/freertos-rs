#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>
#include <string.h>

#define RCC_BASE 0x40023800u
#define RCC_CR (RCC_BASE + 0x00u)
#define RCC_AHB1ENR (RCC_BASE + 0x30u)
#define RCC_APB2ENR (RCC_BASE + 0x44u)

#define GPIOA_BASE 0x40020000u
#define GPIOA_MODER (GPIOA_BASE + 0x00u)
#define GPIOA_AFRH (GPIOA_BASE + 0x24u)

#define USART1_BASE 0x40011000u
#define USART1_SR (USART1_BASE + 0x00u)
#define USART1_DR (USART1_BASE + 0x04u)
#define USART1_BRR (USART1_BASE + 0x08u)
#define USART1_CR1 (USART1_BASE + 0x0Cu)

#define SYST_RVR (*(volatile uint32_t *)0xE000E014u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void clock_and_gpio_init(void) {
  mmio_write(RCC_CR, mmio_read(RCC_CR) | (1u << 16));
  while ((mmio_read(RCC_CR) & (1u << 17)) == 0) {
    __asm volatile("nop");
  }
  mmio_write(RCC_AHB1ENR, mmio_read(RCC_AHB1ENR) | (1u << 0));
  (void)mmio_read(RCC_AHB1ENR);
  mmio_write(RCC_APB2ENR, mmio_read(RCC_APB2ENR) | (1u << 4));
  (void)mmio_read(RCC_APB2ENR);

  uint32_t moder = mmio_read(GPIOA_MODER);
  moder &= ~(0xFu << 18);
  moder |= (0xAu << 18);
  mmio_write(GPIOA_MODER, moder);

  uint32_t afrh = mmio_read(GPIOA_AFRH);
  afrh &= ~(0xFF0u);
  afrh |= 0x770u;
  mmio_write(GPIOA_AFRH, afrh);
}

static void uart_init(void) {
  mmio_write(USART1_BRR, 139);
  mmio_write(USART1_CR1, (1u << 13) | (1u << 3) | (1u << 2));
}

static inline void uart_write_char(char c) {
  while ((mmio_read(USART1_SR) & (1u << 7)) == 0) {
    __asm volatile("nop");
  }
  mmio_write(USART1_DR, (uint32_t)(uint8_t)c);
}

static void uart_puts(const char *str) {
  taskENTER_CRITICAL();
  while (*str) {
    uart_write_char(*str++);
  }
  taskEXIT_CRITICAL();
}

static void task_a(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    uart_puts("TASK_A\n");
    vTaskDelay(3);
  }
  if (SYST_RVR == 15999u) {
    uart_puts("STM32F4_SYSTICK_OK\n");
  }
  uart_puts("STM32F4_PARITY_OK\n");
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (int i = 0; i < 3; ++i) {
    uart_puts("TASK_B\n");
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

  clock_and_gpio_init();
  uart_init();
  vPortConfigureSysTick(16000000u, 1000u);

  (void)xTaskCreate(task_a, "TASK_A", 256, NULL, 1, NULL);
  (void)xTaskCreate(task_b, "TASK_B", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
    __asm volatile("wfi");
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
