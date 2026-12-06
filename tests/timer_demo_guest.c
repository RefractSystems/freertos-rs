#include "FreeRTOS.h"
#include "task.h"
#include "timers.h"

#include <stdint.h>

extern void board_init(void);
extern void board_timer_init(void);
extern void board_uart_puts(const char *s);

static TimerHandle_t g_oneshot = NULL;
static TimerHandle_t g_periodic = NULL;
static uint32_t g_oneshot_count = 0;
static uint32_t g_periodic_count = 0;

static void oneshot_cb(TimerHandle_t xTimer) {
  (void)xTimer;
  g_oneshot_count++;
  if (g_oneshot_count == 1u) {
    board_uart_puts("ONESHOT_1\n");
    (void)xTimerReset(g_oneshot, 0);
  } else {
    board_uart_puts("ONESHOT_2\n");
    (void)xTimerDelete(g_oneshot, 0);
  }
}

static void periodic_cb(TimerHandle_t xTimer) {
  (void)xTimer;
  g_periodic_count++;
  if (g_periodic_count == 1u) {
    board_uart_puts("PERIODIC_1\n");
  } else {
    board_uart_puts("PERIODIC_2\n");
    (void)xTimerStop(g_periodic, 0);
    board_uart_puts("TIMER_DONE\n");
  }
}

int main(void) {
  board_init();
  board_timer_init();

  g_oneshot = xTimerCreate("ONE", 5, pdFALSE, (void *)1, oneshot_cb);
  g_periodic = xTimerCreate("PER", 7, pdTRUE, (void *)2, periodic_cb);
  if (g_oneshot != NULL && g_periodic != NULL) {
    (void)xTimerStart(g_oneshot, 0);
    (void)xTimerStart(g_periodic, 0);
  }
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
