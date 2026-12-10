#include "FreeRTOS.h"
#include "task.h"

#include <stddef.h>
#include <stdint.h>

/* EFR32MG21 peripheral bases (from assets/mcu/silabs/efr32mg21.toml / SVD). */
#define CMU_BASE 0x50008000u
#define CMU_SYSCLKCTRL (CMU_BASE + 0x070u)

#define GPIO_BASE 0x5003C000u
#define GPIO_PORTA_MODEL (GPIO_BASE + 0x004u)
#define GPIO_PORTA_DOUT (GPIO_BASE + 0x010u)
#define GPIO_PORTA_DIN (GPIO_BASE + 0x014u)

#define USART0_BASE 0x50058000u
#define USART0_EN (USART0_BASE + 0x004u)
#define USART0_CMD (USART0_BASE + 0x014u)
#define USART0_TXDATA (USART0_BASE + 0x03Cu)

#define EFR32MG21_CPU_HZ 64000000u
#define EFR32MG21_TICK_HZ 1000u

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void uart_init(void) {
  mmio_write(CMU_SYSCLKCTRL, 1u); /* FSRCO default system clock */
  mmio_write(USART0_EN, 1u);      /* EN.EN = 1 */
  mmio_write(USART0_CMD, 4u);     /* CMD.TXEN = 1 */
}

static void uart_puts_raw(const char *str) {
  while (*str != '\0') {
    mmio_write(USART0_TXDATA, (uint32_t)(uint8_t)(*str++));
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
    mmio_write(GPIO_PORTA_DOUT, out);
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
    uint32_t din = mmio_read(GPIO_PORTA_DIN) & 1u;
    if (din != 0u) {
      uart_puts_atomic("TASK_B DIN=1\n");
    } else {
      uart_puts_atomic("TASK_B DIN=0\n");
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
  uart_init();
  /* Configure PA0 as push-pull output (MODEL.MODE0 = 4). */
  mmio_write(GPIO_PORTA_MODEL, 4u);
  mmio_write(GPIO_PORTA_DOUT, 0u);

  vPortConfigureSysTick(EFR32MG21_CPU_HZ, EFR32MG21_TICK_HZ);
  uart_puts_raw("EFR32MG21_CM33_BOOT\n");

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
