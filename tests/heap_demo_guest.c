#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

void vApplicationMallocFailedHook(void) {
  board_uart_puts("MALLOC_FAILED_HOOK\n");
}

static void heap_task(void *arg) {
  (void)arg;
  size_t before = xPortGetFreeHeapSize();
  uint8_t *p1 = (uint8_t *)pvPortMalloc(128u);
  uint8_t *p2 = (uint8_t *)pvPortMalloc(256u);
  if (p1 != NULL && p2 != NULL) {
    p1[0] = 0xA5u;
    p2[0] = 0x5Au;
    size_t during = xPortGetFreeHeapSize();
    if (p1[0] == 0xA5u && p2[0] == 0x5Au && during < before) {
      board_uart_puts("HEAP_ALLOC_OK\n");
    }
  }
  vPortFree(p1);
  vPortFree(p2);
  size_t after = xPortGetFreeHeapSize();
  if (after == before) {
    board_uart_puts("HEAP_FREE_OK\n");
  }
  void *oom = pvPortMalloc(0x100000u);
  if (oom == NULL) {
    board_uart_puts("HEAP_OOM_NULL\n");
  }
  board_uart_puts("HEAP_DONE\n");
  vTaskDelete(NULL);
}

int main(void) {
  board_init();
  (void)xTaskCreate(heap_task, "HEAP", 512, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
