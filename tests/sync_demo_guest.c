#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

static SemaphoreHandle_t g_sem = NULL;
static SemaphoreHandle_t g_mtx = NULL;

static void high_task(void *arg) {
  (void)arg;
  board_uart_puts("HIGH_WAIT_SEM\n");
  if (xSemaphoreTake(g_sem, portMAX_DELAY) == pdTRUE) {
    board_uart_puts("HIGH_GOT_SEM\n");
  }
  if (xSemaphoreTake(g_mtx, portMAX_DELAY) == pdTRUE) {
    board_uart_puts("HIGH_GOT_MTX\n");
    (void)xSemaphoreGive(g_mtx);
    board_uart_puts("SYNC_DONE\n");
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void low_task(void *arg) {
  (void)arg;
  if (xSemaphoreTake(g_mtx, portMAX_DELAY) == pdTRUE) {
    board_uart_puts("LOW_LOCK\n");
    (void)xSemaphoreGive(g_sem);
    board_uart_puts("LOW_UNLOCK\n");
    (void)xSemaphoreGive(g_mtx);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

int main(void) {
  board_init();

  g_sem = xSemaphoreCreateBinary();
  g_mtx = xSemaphoreCreateMutex();
  if (g_sem != NULL && xSemaphoreGive(g_sem) == pdTRUE &&
      xSemaphoreTake(g_sem, 0) == pdTRUE) {
    board_uart_puts("SEM_OK\n");
  }

  (void)xTaskCreate(high_task, "HIGH", 256, NULL, 2, NULL);
  (void)xTaskCreate(low_task, "LOW", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
