#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

#define TWAI_BASE 0x6002B000u
#define TWAI_REG_MODE (TWAI_BASE + 0x00u)
#define TWAI_REG_CMD (TWAI_BASE + 0x04u)
#define TWAI_REG_STATUS (TWAI_BASE + 0x08u)
#define TWAI_REG_DATA_0 (TWAI_BASE + 0x40u)
#define TWAI_REG_RX_MESSAGE_CNT (TWAI_BASE + 0x74u)

#define TWAI_MODE_RESET (1u << 0)
#define TWAI_MODE_RX_FILTER (1u << 3)
#define TWAI_CMD_TX_REQ (1u << 0)
#define TWAI_CMD_RELEASE_BUF (1u << 2)
#define TWAI_STATUS_TBS (1u << 2)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static QueueHandle_t g_rx_queue = NULL;

static void twai_init(void) {
  mmio_write(TWAI_REG_MODE, TWAI_MODE_RESET);
  for (uint32_t i = 0; i < 4u; ++i) {
    mmio_write(TWAI_REG_DATA_0 + i * 4u, 0u);
  }
  for (uint32_t i = 4u; i < 8u; ++i) {
    mmio_write(TWAI_REG_DATA_0 + i * 4u, 0xFFu);
  }
  mmio_write(TWAI_REG_MODE, TWAI_MODE_RX_FILTER);
}

static void twai_rx_task(void *arg) {
  (void)arg;
  board_uart_puts("ESP32C6_RX_TASK_START\n");
  int ticked = 0;
  for (;;) {
    if (mmio_read(TWAI_REG_RX_MESSAGE_CNT) > 0u) {
      uint32_t b0 = mmio_read(TWAI_REG_DATA_0 + 0u * 4u) & 0xFFu;
      uint32_t b1 = mmio_read(TWAI_REG_DATA_0 + 1u * 4u) & 0xFFu;
      uint32_t b2 = mmio_read(TWAI_REG_DATA_0 + 2u * 4u) & 0xFFu;
      uint32_t id = (b1 << 3) | (b2 >> 5);
      uint32_t dlc = b0 & 0x0Fu;
      uint32_t d0 = mmio_read(TWAI_REG_DATA_0 + 3u * 4u) & 0xFFu;
      uint32_t d1 = mmio_read(TWAI_REG_DATA_0 + 4u * 4u) & 0xFFu;
      uint32_t d2 = mmio_read(TWAI_REG_DATA_0 + 5u * 4u) & 0xFFu;
      uint32_t d3 = mmio_read(TWAI_REG_DATA_0 + 6u * 4u) & 0xFFu;
      mmio_write(TWAI_REG_CMD, TWAI_CMD_RELEASE_BUF);

      if (id == 0x123u && dlc == 4u) {
        uint32_t word = (d0 << 24) | (d1 << 16) | (d2 << 8) | d3;
        (void)xQueueSend(g_rx_queue, &word, 0);
      }
    }
    taskYIELD();
  }
}

static void twai_tx_task(void *arg) {
  (void)arg;
  uint32_t rx_word = 0u;
  if (xQueueReceive(g_rx_queue, &rx_word, portMAX_DELAY) == pdTRUE &&
      rx_word == 0xDEADBEEFu) {
    board_uart_puts("ESP32C6_TWAI_RX_OK\n");

    while ((mmio_read(TWAI_REG_STATUS) & TWAI_STATUS_TBS) == 0u) {
      taskYIELD();
    }
    mmio_write(TWAI_REG_DATA_0 + 0u * 4u, 4u);
    mmio_write(TWAI_REG_DATA_0 + 1u * 4u, (0x321u >> 3) & 0xFFu);
    mmio_write(TWAI_REG_DATA_0 + 2u * 4u, (0x321u & 0x07u) << 5);
    mmio_write(TWAI_REG_DATA_0 + 3u * 4u, 0xCAu);
    mmio_write(TWAI_REG_DATA_0 + 4u * 4u, 0xFEu);
    mmio_write(TWAI_REG_DATA_0 + 5u * 4u, 0xBAu);
    mmio_write(TWAI_REG_DATA_0 + 6u * 4u, 0xBEu);
    mmio_write(TWAI_REG_CMD, TWAI_CMD_TX_REQ);
    board_uart_puts("ESP32C6_TWAI_TX\n");
  }

  for (;;) {
    vTaskDelay(100);
  }
}

int main(void) {
  board_init();
  twai_init();
  board_uart_puts("ESP32C6_BOOT\n");

  g_rx_queue = xQueueCreate(4, sizeof(uint32_t));
  (void)xTaskCreate(twai_rx_task, "TWAI_RX", 256, NULL, 1, NULL);
  (void)xTaskCreate(twai_tx_task, "TWAI_TX", 256, NULL, 2, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
