#include "FreeRTOS.h"
#include "event_groups.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

#define BIT_0 (1u << 0)
#define BIT_1 (1u << 1)
#define BIT_2 (1u << 2)
#define BIT_3 (1u << 3)
#define BIT_SYNC_A (1u << 4)
#define BIT_SYNC_B (1u << 5)

static EventGroupHandle_t g_eg = NULL;

static void waiter_task(void *arg) {
  (void)arg;
  board_uart_puts("EG_WAIT\n");
  EventBits_t got = xEventGroupWaitBits(g_eg, BIT_0 | BIT_1, pdTRUE, pdTRUE,
                                        portMAX_DELAY);
  if ((got & (BIT_0 | BIT_1)) == (BIT_0 | BIT_1)) {
    board_uart_puts("EG_GOT_ALL\n");
  }
  (void)xEventGroupSetBits(g_eg, BIT_2 | BIT_3);
  EventBits_t prev = xEventGroupClearBits(g_eg, BIT_3);
  if ((prev & BIT_3) != 0u) {
    board_uart_puts("EG_CLEARED\n");
  }
  (void)xEventGroupSync(g_eg, BIT_SYNC_A, BIT_SYNC_A | BIT_SYNC_B,
                        portMAX_DELAY);
  board_uart_puts("EG_SYNC_A\n");
  board_uart_puts("EG_DONE\n");
  vTaskDelete(NULL);
}

static void setter_task(void *arg) {
  (void)arg;
  board_uart_puts("EG_SET_0\n");
  (void)xEventGroupSetBits(g_eg, BIT_0);
  board_uart_puts("EG_SET_1\n");
  (void)xEventGroupSetBits(g_eg, BIT_1);
  board_uart_puts("EG_SYNC_B_ENTER\n");
  (void)xEventGroupSync(g_eg, BIT_SYNC_B, BIT_SYNC_A | BIT_SYNC_B,
                        portMAX_DELAY);
  vTaskDelete(NULL);
}

int main(void) {
  board_init();

  g_eg = xEventGroupCreate();
  if (g_eg != NULL) {
    (void)xTaskCreate(waiter_task, "WAIT", 512, NULL, 2, NULL);
    (void)xTaskCreate(setter_task, "SET", 512, NULL, 1, NULL);
  }
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
