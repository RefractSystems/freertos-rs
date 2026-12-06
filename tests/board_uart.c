#include <stddef.h>
#include <stdint.h>
#include <string.h>

extern int main(void);

__attribute__((weak)) void board_timer_init(void) {}

#if defined(__arm__)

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

void board_init(void) {
  mmio_write(CLOCK_TASKS_HFCLKSTART, 1);
  while (mmio_read(CLOCK_EVENTS_HFCLKSTARTED) == 0) {
    __asm volatile("nop");
  }
  mmio_write(UARTE_ENABLE, 0);
  mmio_write(UARTE_PSEL_TXD, 9);
  mmio_write(UARTE_PSEL_RXD, 11);
  mmio_write(UARTE_BAUDRATE, 0x01D7E400u);
  mmio_write(UARTE_CONFIG, 0);
  mmio_write(UARTE_ENABLE, 8);
}

void board_uart_puts(const char *str) {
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

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  memcpy(__data_start__, __data_load__,
         (size_t)((uintptr_t)__data_end__ - (uintptr_t)__data_start__));
  memset(__bss_start__, 0,
         (size_t)((uintptr_t)__bss_end__ - (uintptr_t)__bss_start__));

  (void)main();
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

#elif defined(__riscv)

#define PCR_UART0_CONF 0x60096000UL
#define IO_MUX_GPIO0 0x60090004UL
#define GPIO_ENABLE 0x60091020UL
#define GPIO_OUT_W1TS 0x60091008UL
#define ESP_UART0_FIFO 0x60000000UL

static inline void mmio_write32(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

void board_init(void) {
  mmio_write32(PCR_UART0_CONF, 1);
  mmio_write32(IO_MUX_GPIO0, 0x800);
  mmio_write32(GPIO_ENABLE, 1);
  mmio_write32(GPIO_OUT_W1TS, 1);
}

void board_uart_puts(const char *s) {
  while (*s) {
    mmio_write32(ESP_UART0_FIFO, (uint32_t)(unsigned char)*s++);
  }
}

__attribute__((weak)) void vApplicationStackOverflowHook(void *xTask,
                                                       char *pcTaskName) {
  (void)xTask;
  (void)pcTaskName;
  for (;;) {
  }
}

__attribute__((weak)) void vApplicationMallocFailedHook(void) {
  for (;;) {
  }
}

extern char _bss_start[];
extern char _bss_end[];
extern char _stack_top[];

void _init_c(void) {
  size_t count = (size_t)((uintptr_t)_bss_end - (uintptr_t)_bss_start);
  memset(_bss_start, 0, count);
}

__attribute__((naked, section(".text.entry"))) void _start(void) {
  __asm volatile("la sp, _stack_top\n"
                 "call _init_c\n"
                 "call main\n"
                 "1: j 1b\n");
}

#else
#error "Unsupported architecture for board_uart.c"
#endif
