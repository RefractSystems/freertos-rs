#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

static TaskHandle_t g_waiter = NULL;

static void waiter_task(void *arg) {
  (void)arg;
  uint32_t value = 0;
  board_uart_puts("NOTIFY_WAIT_START\n");
  if (xTaskNotifyWait(0, 0xFFu, &value, portMAX_DELAY) == pdTRUE &&
      value == 0x05u) {
    board_uart_puts("NOTIFY_WAIT_GOT\n");
  }
  uint32_t count = ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
  if (count >= 1u) {
    board_uart_puts("NOTIFY_TAKE_OK\n");
  }
  board_uart_puts("NOTIFY_DONE\n");
  vTaskDelete(NULL);
}

static void notifier_task(void *arg) {
  (void)arg;
  board_uart_puts("NOTIFY_SEND_BITS\n");
  (void)xTaskNotify(g_waiter, 0x05u, eSetBits);
  board_uart_puts("NOTIFY_GIVE\n");
  (void)xTaskNotifyGive(g_waiter);
  vTaskDelete(NULL);
}

int main(void) {
  board_init();

  if (xTaskCreate(waiter_task, "WAIT", 512, NULL, 2, &g_waiter) == pdPASS &&
      g_waiter != NULL) {
    (void)xTaskCreate(notifier_task, "NTFY", 512, NULL, 1, NULL);
  }
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
