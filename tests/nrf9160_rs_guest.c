#include "FreeRTOS.h"
#include "task.h"

#include <stddef.h>
#include <stdint.h>

/* nRF9160 peripheral bases (from assets/mcu/nordic/nrf9160.toml / SVD). */
#define UARTE0_BASE 0x40008000u
#define UARTE0_TASKS_STARTTX (UARTE0_BASE + 0x008u)
#define UARTE0_ENABLE (UARTE0_BASE + 0x500u)
#define UARTE0_TXD_PTR (UARTE0_BASE + 0x544u)
#define UARTE0_TXD_MAXCNT (UARTE0_BASE + 0x548u)

#define GPIO_P0_BASE 0x50842500u
#define GPIO_OUTSET (GPIO_P0_BASE + 0x008u)
#define GPIO_OUTCLR (GPIO_P0_BASE + 0x00Cu)
#define GPIO_IN (GPIO_P0_BASE + 0x010u)
#define GPIO_DIRSET (GPIO_P0_BASE + 0x018u)

#define NRF9160_CPU_HZ 64000000u
#define NRF9160_TICK_HZ 1000u
#define LED_PIN_MASK (1u << 2)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void uarte0_putc(char c) {
  volatile uint8_t byte = (uint8_t)c;
  mmio_write(UARTE0_TXD_PTR, (uint32_t)(uintptr_t)&byte);
  mmio_write(UARTE0_TXD_MAXCNT, 1u);
  mmio_write(UARTE0_ENABLE, 8u);
  mmio_write(UARTE0_TASKS_STARTTX, 1u);
}

static void uart_puts_raw(const char *str) {
  while (*str != '\0') {
    uarte0_putc(*str++);
  }
}

static void uart_puts_atomic(const char *str) {
  taskENTER_CRITICAL();
  uart_puts_raw(str);
  taskEXIT_CRITICAL();
}

static TaskHandle_t g_task_b_handle = NULL;

static void task_a(void *arg) {
  (void)arg;
  uint32_t out = 0u;
  for (int i = 0; i < 4; ++i) {
    if (out != 0u) {
      mmio_write(GPIO_OUTSET, LED_PIN_MASK);
    } else {
      mmio_write(GPIO_OUTCLR, LED_PIN_MASK);
    }
    uart_puts_atomic("TASK_A\n");
    if (g_task_b_handle != NULL) {
      (void)xTaskNotifyGive(g_task_b_handle);
    }
    out ^= 1u;
    vTaskDelay(2);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (int i = 0; i < 4; ++i) {
    (void)ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    uint32_t din = (mmio_read(GPIO_IN) & LED_PIN_MASK) != 0u ? 1u : 0u;
    if (din != 0u) {
      uart_puts_atomic("TASK_B IN=1\n");
    } else {
      uart_puts_atomic("TASK_B IN=0\n");
    }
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

static void default_handler(void) {
  for (;;) {
  }
}

int main(void) {
  /* Configure LED pin (P0.02) as output, initially low. */
  mmio_write(GPIO_DIRSET, LED_PIN_MASK);
  mmio_write(GPIO_OUTCLR, LED_PIN_MASK);

  vPortConfigureSysTick(NRF9160_CPU_HZ, NRF9160_TICK_HZ);
  uart_puts_raw("NRF9160_CM33_BOOT\n");

  xTaskCreate(task_b, "task_b", 128, NULL, tskIDLE_PRIORITY + 1,
              &g_task_b_handle);
  xTaskCreate(task_a, "task_a", 128, NULL, tskIDLE_PRIORITY + 1, NULL);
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
    [4] = default_handler,
    [5] = default_handler,
    [6] = default_handler,
    [7] = default_handler,
    [11] = SVC_Handler,
    [12] = default_handler,
    [14] = PendSV_Handler,
    [15] = SysTick_Handler,
};
