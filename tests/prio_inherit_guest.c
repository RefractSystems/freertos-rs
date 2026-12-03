#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include <stdint.h>
#include <string.h>

#define CLOCK_BASE 0x40000000u
#define CLOCK_TASKS_HFCLKSTART (CLOCK_BASE + 0x000u)
#define CLOCK_EVENTS_HFCLKSTARTED (CLOCK_BASE + 0x100u)

#define UARTE0_BASE 0x40002000u
#define UARTE_TASKS_STARTTX (UARTE0_BASE + 0x008u)
#define UARTE_EVENTS_ENDTX (UARTE0_BASE + 0x120u)
#define UARTE_PSEL_TXD (UARTE0_BASE + 0x508u)
#define UARTE_PSEL_RXD (UARTE0_BASE + 0x50Cu)
#define UARTE_BAUDRATE (UARTE0_BASE + 0x524u)
#define UARTE_CONFIG (UARTE0_BASE + 0x56Cu)
#define UARTE_ENABLE (UARTE0_BASE + 0x500u)
#define UARTE_TXD_PTR (UARTE0_BASE + 0x544u)
#define UARTE_TXD_MAXCNT (UARTE0_BASE + 0x548u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void clock_init(void) {
  mmio_write(CLOCK_TASKS_HFCLKSTART, 1);
  while (mmio_read(CLOCK_EVENTS_HFCLKSTARTED) == 0) {
    __asm volatile("nop");
  }
}

static void uart_init(void) {
  mmio_write(UARTE_ENABLE, 0);
  mmio_write(UARTE_PSEL_TXD, 9);
  mmio_write(UARTE_PSEL_RXD, 11);
  mmio_write(UARTE_BAUDRATE, 0x01D7E400u);
  mmio_write(UARTE_CONFIG, 0);
  mmio_write(UARTE_ENABLE, 8);
}

static void uart_write_atomic(const char *str) {
  size_t len = strlen(str);
  if (len == 0) {
    return;
  }
  uint32_t primask;
  __asm volatile("mrs %0, primask\n\tcpsid i" : "=r"(primask)::"memory");
  mmio_write(UARTE_TXD_PTR, (uint32_t)(uintptr_t)str);
  mmio_write(UARTE_TXD_MAXCNT, (uint32_t)len);
  mmio_write(UARTE_TASKS_STARTTX, 1);
  while (mmio_read(UARTE_EVENTS_ENDTX) == 0) {
    __asm volatile("nop");
  }
  mmio_write(UARTE_EVENTS_ENDTX, 0);
  if ((primask & 1u) == 0u) {
    __asm volatile("cpsie i" ::: "memory");
  }
}

static SemaphoreHandle_t g_mtx = NULL;

static void low_task(void *arg) {
  (void)arg;
  if (xSemaphoreTake(g_mtx, portMAX_DELAY) == pdTRUE) {
    uart_write_atomic("LOW_LOCK\n");
    /* Spin until tick 20 so Med (tick 5) and High (tick 10) both wake up
     * while Low still holds the mutex. With priority inheritance, High's block
     * at tick 10 boosts Low above Med so Low reaches tick 20 and unlocks. */
    while (xTaskGetTickCount() < 20u) {
      __asm volatile("nop");
    }
    uart_write_atomic("LOW_UNLOCK\n");
    (void)xSemaphoreGive(g_mtx);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void med_task(void *arg) {
  (void)arg;
  vTaskDelay(5);
  uart_write_atomic("MED_START\n");
  /* Without priority inheritance, Med (prio 2) starves Low (prio 1) until
   * tick 50 and prints MED_DONE before LOW_UNLOCK and HIGH_GOT. */
  while (xTaskGetTickCount() < 50u) {
    __asm volatile("nop");
  }
  uart_write_atomic("MED_DONE\n");
  for (;;) {
    vTaskDelay(100);
  }
}

static void high_task(void *arg) {
  (void)arg;
  vTaskDelay(10);
  uart_write_atomic("HIGH_WAIT\n");
  if (xSemaphoreTake(g_mtx, portMAX_DELAY) == pdTRUE) {
    uart_write_atomic("HIGH_GOT\n");
    (void)xSemaphoreGive(g_mtx);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  memcpy(__data_start__, __data_load__,
         (size_t)((uintptr_t)__data_end__ - (uintptr_t)__data_start__));
  memset(__bss_start__, 0,
         (size_t)((uintptr_t)__bss_end__ - (uintptr_t)__bss_start__));

  clock_init();
  uart_init();

  g_mtx = xSemaphoreCreateMutex();
  (void)xTaskCreate(low_task, "LOW", 256, NULL, 1, NULL);
  (void)xTaskCreate(med_task, "MED", 256, NULL, 2, NULL);
  (void)xTaskCreate(high_task, "HIGH", 256, NULL, 3, NULL);
  vTaskStartScheduler();
  for (;;) {
    __asm volatile("wfi");
  }
}

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

static void Default_Handler(void) {
  for (;;) {
    __asm volatile("wfi");
  }
}

__attribute__((section(".vectors"), used))
const uint32_t vectors[16] = {
    0x20040000u,
    (uint32_t)(uintptr_t)Reset_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    0,
    0,
    0,
    0,
    (uint32_t)(uintptr_t)SVC_Handler,
    (uint32_t)(uintptr_t)Default_Handler,
    0,
    (uint32_t)(uintptr_t)PendSV_Handler,
    (uint32_t)(uintptr_t)SysTick_Handler,
};
