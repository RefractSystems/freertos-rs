#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_timer_init(void);
extern void board_uart_puts(const char *s);

#define STATIC_TASK_STACK_WORDS 256u

static StackType_t g_static_stack[STATIC_TASK_STACK_WORDS];
static StaticTask_t g_static_tcb;
static TaskHandle_t g_worker_handle = NULL;
static volatile uint32_t g_crit_count = 0u;
static volatile uint32_t g_worker_ready = 0u;

static void static_task(void *arg) {
  (void)arg;
  vTaskEnterCritical();
  g_crit_count += 1u;
  vTaskExitCritical();
  if (g_crit_count == 1u) {
    board_uart_puts("CRIT_OK\n");
  }
  board_uart_puts("STATIC_OK\n");
  vTaskDelete(NULL);
}

static void worker_task(void *arg) {
  (void)arg;
  g_worker_ready = 1u;
  vTaskDelay(1u);
  board_uart_puts("WORKER_RESUMED\n");
  TickType_t last_wake = xTaskGetTickCount();
  vTaskDelayUntil(&last_wake, 2u);
  board_uart_puts("WORKER_DELAY_UNTIL\n");
  if (xTaskGetTickCount() > 0u) {
    board_uart_puts("TICK_OK\n");
  }
  board_uart_puts("WORKER_DELETE\n");
  vTaskDelete(NULL);
}

static void ctrl_task(void *arg) {
  (void)arg;
  while (g_worker_ready == 0u) {
    vTaskDelay(1u);
  }
  board_uart_puts("CTRL_SUSPEND_WORKER\n");
  vTaskSuspend(g_worker_handle);
  vTaskDelay(3u);
  board_uart_puts("CTRL_RESUME_WORKER\n");
  vTaskResume(g_worker_handle);
  vTaskDelay(5u);
  board_uart_puts("TASK_DONE\n");
  for (;;) {
    vTaskDelay(100u);
  }
}

int main(void) {
  board_init();
  board_timer_init();

  (void)xTaskCreateStatic(static_task, "STAT", STATIC_TASK_STACK_WORDS, NULL,
                          3u, g_static_stack, &g_static_tcb);
  (void)xTaskCreate(worker_task, "WORK", 256u, NULL, 2u, &g_worker_handle);
  (void)xTaskCreate(ctrl_task, "CTRL", 256u, NULL, 1u, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
