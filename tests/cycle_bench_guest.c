#include "FreeRTOS.h"
#include "task.h"

#include <stdint.h>

extern void board_init(void);
extern void board_uart_puts(const char *s);

#define BENCH_WARMUP_YIELDS 10u
#define BENCH_PAIRS 100u
#define BENCH_SWITCHES (BENCH_PAIRS * 2u)

static volatile uint32_t g_pong_count = 0u;

#if defined(__arm__)
#define COREDEBUG_DEMCR (*(volatile uint32_t *)0xE000EDFCu)
#define DWT_CTRL (*(volatile uint32_t *)0xE0001000u)
#define DWT_CYCCNT (*(volatile uint32_t *)0xE0001004u)

static void cycle_counter_init(void) {
  COREDEBUG_DEMCR |= (1u << 24);
  DWT_CYCCNT = 0u;
  DWT_CTRL |= 1u;
}

static inline uint32_t cycle_counter_read(void) { return DWT_CYCCNT; }
#elif defined(__riscv)
static void cycle_counter_init(void) {}

static inline uint32_t cycle_counter_read(void) {
  uint32_t val = 0u;
  __asm__ volatile("csrr %0, mcycle" : "=r"(val));
  return val;
}
#else
static void cycle_counter_init(void) {}
static inline uint32_t cycle_counter_read(void) { return 0u; }
#endif

static void puts_u32(uint32_t val) {
  char buf[12];
  uint32_t idx = 0u;
  if (val == 0u) {
    board_uart_puts("0");
    return;
  }
  while (val > 0u && idx < sizeof(buf)) {
    buf[idx++] = (char)('0' + (val % 10u));
    val /= 10u;
  }
  char out[12];
  for (uint32_t i = 0u; i < idx; ++i) {
    out[i] = buf[idx - 1u - i];
  }
  out[idx] = '\0';
  board_uart_puts(out);
}

static void pong_task(void *arg) {
  (void)arg;
  for (;;) {
    g_pong_count = g_pong_count + 1u;
    taskYIELD();
  }
}

static void ping_task(void *arg) {
  (void)arg;
  cycle_counter_init();

  for (uint32_t i = 0u; i < BENCH_WARMUP_YIELDS; ++i) {
    taskYIELD();
  }

  uint32_t before_pong = g_pong_count;
  uint32_t start = cycle_counter_read();
  for (uint32_t i = 0u; i < BENCH_PAIRS; ++i) {
    taskYIELD();
  }
  uint32_t end = cycle_counter_read();
  uint32_t after_pong = g_pong_count;

  uint32_t total_cycles = end - start;
  uint32_t per_switch = total_cycles / BENCH_SWITCHES;
  uint32_t pong_delta = after_pong - before_pong;

  board_uart_puts("CYCLE_BENCH_PONGS=");
  puts_u32(pong_delta);
  board_uart_puts("\nCYCLE_BENCH_TOTAL=");
  puts_u32(total_cycles);
  board_uart_puts("\nCYCLE_BENCH_PER_SWITCH=");
  puts_u32(per_switch);
  board_uart_puts("\nCYCLE_BENCH_DONE\n");

  for (;;) {
    vTaskDelay(100);
  }
}

int main(void) {
  board_init();
  (void)xTaskCreate(pong_task, "PONG", 256, NULL, 1, NULL);
  (void)xTaskCreate(ping_task, "PING", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
  return 0;
}
