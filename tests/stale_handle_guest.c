#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

static volatile uint32_t g_t2_notified = 0u;

static void worker_t1(void *arg) {
  (void)arg;
  for (;;) {
    vTaskDelay(10);
  }
}

static void worker_t2(void *arg) {
  (void)arg;
  uint32_t count = ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
  g_t2_notified = count;
  if (count == 1u) {
    board_uart_puts("LIVE_TASK_NOTIFY_OK\n");
  } else {
    board_uart_puts("ERR_LIVE_TASK_CORRUPTED\n");
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void uaf_test_task(void *arg) {
  (void)arg;

  TaskHandle_t t1 = NULL;
  if (xTaskCreate(worker_t1, "WT1", 256, NULL, 1, &t1) != pdPASS ||
      t1 == NULL) {
    board_uart_puts("ERR_CREATE_T1\n");
    for (;;) {
      vTaskDelay(100);
    }
  }
  vTaskDelete(t1);

  TaskHandle_t t2 = NULL;
  if (xTaskCreate(worker_t2, "WT2", 256, NULL, 3, &t2) != pdPASS ||
      t2 == NULL) {
    board_uart_puts("ERR_CREATE_T2\n");
    for (;;) {
      vTaskDelay(100);
    }
  }

  /* Stale handle t1 must be rejected even when t2 reuses the same slot. */
  if (xTaskNotifyGive(t1) == pdFALSE) {
    board_uart_puts("STALE_TASK_REJECTED\n");
  } else {
    board_uart_puts("ERR_STALE_ACCEPTED\n");
  }

  /* Suspend/resume on stale t1 must also be harmless. */
  vTaskSuspend(t1);
  vTaskResume(t1);
  board_uart_puts("STALE_TASK_SAFE\n");

  if (xTaskNotifyGive(t2) != pdPASS) {
    board_uart_puts("ERR_NOTIFY_T2\n");
  }

  board_uart_puts("STALE_HANDLE_DONE\n");
  for (;;) {
    vTaskDelay(100);
  }
}

int main(void) {
  board_init();
  (void)xTaskCreate(uaf_test_task, "UAF", 256, NULL, 2, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
