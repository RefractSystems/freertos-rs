#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

static QueueHandle_t g_dyn_q = NULL;

static void consumer_task(void *arg) {
  (void)arg;
  for (;;) {
    uint32_t val = 0;
    if (xQueueReceive(g_dyn_q, &val, portMAX_DELAY) == pdTRUE) {
      if (val == 1u) {
        board_uart_puts("CONS_RECV=1\n");
      } else if (val == 2u) {
        board_uart_puts("CONS_RECV=2\n");
      }
    }
  }
}

static void producer_task(void *arg) {
  (void)arg;
  uint32_t v1 = 1u;
  uint32_t v2 = 2u;

  board_uart_puts("PROD_SEND_1\n");
  (void)xQueueSend(g_dyn_q, &v1, portMAX_DELAY);

  board_uart_puts("PROD_SEND_2\n");
  (void)xQueueSend(g_dyn_q, &v2, portMAX_DELAY);

  board_uart_puts("PROD_DONE\n");
  for (;;) {
    vTaskDelay(100);
  }
}

int main(void) {
  board_init();

  QueueHandle_t isr_q = xQueueCreate(2, sizeof(uint32_t));
  if (isr_q != NULL) {
    uint32_t tx_isr = 0xCAFEBABEu;
    uint32_t rx_isr = 0u;
    BaseType_t woken = pdFALSE;
    if (xQueueSendFromISR(isr_q, &tx_isr, &woken) == pdTRUE &&
        xQueueReceiveFromISR(isr_q, &rx_isr, &woken) == pdTRUE &&
        rx_isr == tx_isr) {
      board_uart_puts("ISR_STATIC_OK\n");
    }
  }

  g_dyn_q = xQueueCreate(2, sizeof(uint32_t));
  (void)xTaskCreate(consumer_task, "CONS", 256, NULL, 2, NULL);
  (void)xTaskCreate(producer_task, "PROD", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
