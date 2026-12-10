#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include <stdint.h>

#define LPUART1_BASE 0x4032C000u
#define LPUART2_BASE 0x40330000u
#define LPUART_STAT_OFF 0x14u
#define LPUART_CTRL_OFF 0x18u
#define LPUART_DATA_OFF 0x1Cu

#define LPUART_STAT_TDRE (1u << 23)
#define LPUART_STAT_RDRF (1u << 21)
#define LPUART_CTRL_TE (1u << 19)
#define LPUART_CTRL_RE (1u << 18)

#define SCB_CPACR (*(volatile uint32_t *)0xE000ED88u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void lpuart_init(uint32_t base) {
  mmio_write(base + LPUART_CTRL_OFF, LPUART_CTRL_TE | LPUART_CTRL_RE);
}

static void lpuart_putc(uint32_t base, uint8_t byte) {
  while ((mmio_read(base + LPUART_STAT_OFF) & LPUART_STAT_TDRE) == 0u) {
  }
  mmio_write(base + LPUART_DATA_OFF, byte);
}

static void lpuart_puts(uint32_t base, const char *str) {
  while (*str) {
    lpuart_putc(base, (uint8_t)*str++);
  }
}

static void console_puts(const char *str) {
  taskENTER_CRITICAL();
  lpuart_puts(LPUART2_BASE, str);
  taskEXIT_CRITICAL();
}

static QueueHandle_t g_pong_queue = NULL;

static void uart_rx_task(void *arg) {
  (void)arg;
  uint8_t buf[32];
  uint32_t len = 0u;

  for (;;) {
    while ((mmio_read(LPUART1_BASE + LPUART_STAT_OFF) & LPUART_STAT_RDRF) != 0u) {
      uint8_t ch = (uint8_t)(mmio_read(LPUART1_BASE + LPUART_DATA_OFF) & 0xFFu);
      if (ch == (uint8_t)'\n') {
        const char *prefix = "PONG_UART_";
        if (len >= 11u) {
          int match = 1;
          for (uint32_t i = 0; i < 10u; i++) {
            if (buf[i] != (uint8_t)prefix[i]) {
              match = 0;
              break;
            }
          }
          if (match) {
            uint8_t round_ch = buf[10];
            (void)xQueueSend(g_pong_queue, &round_ch, 0);
          }
        }
        len = 0u;
      } else if (len < (uint32_t)(sizeof(buf) - 1u)) {
        buf[len++] = ch;
      } else {
        len = 0u;
      }
    }
    vTaskDelay(1);
  }
}

static void uart_tx_task(void *arg) {
  (void)arg;
  vTaskDelay(3);

  for (uint32_t round = 0; round < 2u; round++) {
    char frame[13] = "PING_UART_0\n";
    frame[10] = (char)('0' + round);
    lpuart_puts(LPUART1_BASE, frame);

    char log_ping[20] = "S32K344_UART_PING=0\n";
    log_ping[18] = (char)('0' + round);
    console_puts(log_ping);

    uint8_t rx_ch = 0u;
    if (xQueueReceive(g_pong_queue, &rx_ch, portMAX_DELAY) == pdTRUE &&
        rx_ch == (uint8_t)('0' + round)) {
      char log_ok[23] = "S32K344_UART_PONG_OK=0\n";
      log_ok[21] = (char)rx_ch;
      console_puts(log_ok);
    } else {
      console_puts("S32K344_UART_PONG_ERR\n");
    }
    vTaskDelay(2);
  }

  for (;;) {
    vTaskDelay(10);
  }
}

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  uint32_t *src = __data_load__;
  for (uint32_t *dst = __data_start__; dst < __data_end__; ++dst, ++src) {
    *dst = *src;
  }
  for (uint32_t *bss = __bss_start__; bss < __bss_end__; ++bss) {
    *bss = 0u;
  }

  SCB_CPACR |= (0xFu << 20);
  __asm volatile("dsb");
  __asm volatile("isb");

  lpuart_init(LPUART2_BASE);
  lpuart_init(LPUART1_BASE);
  vPortConfigureSysTick(160000000u, 1000u);
  console_puts("S32K344_UART_C_BOOT\n");

  g_pong_queue = xQueueCreate(4, sizeof(uint8_t));
  (void)xTaskCreate(uart_rx_task, "UART_RX", 256, NULL, 2, NULL);
  (void)xTaskCreate(uart_tx_task, "UART_TX", 256, NULL, 1, NULL);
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
