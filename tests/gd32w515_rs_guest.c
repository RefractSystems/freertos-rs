#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include <stddef.h>
#include <stdint.h>

/* GD32W515 peripheral bases (SVD-derived). */
#define RCU_BASE 0x40023800u
#define RCU_AHB1EN (RCU_BASE + 0x30u)
#define RCU_APB2EN (RCU_BASE + 0x44u)

#define USART0_BASE 0x40004800u
#define USART0_CTL0 (USART0_BASE + 0x00u)
#define USART0_TDATA (USART0_BASE + 0x28u)

#define GPIOA_BASE 0x40020000u
#define GPIOA_CTL (GPIOA_BASE + 0x00u)
#define GPIOA_BOP (GPIOA_BASE + 0x18u)
#define GPIOA_BC (GPIOA_BASE + 0x28u)

#define GPIOB_BASE 0x40020400u
#define GPIOB_CTL (GPIOB_BASE + 0x00u)
#define GPIOB_BOP (GPIOB_BASE + 0x18u)
#define GPIOB_BC (GPIOB_BASE + 0x28u)

#define SPI0_BASE 0x40013000u
#define SPI0_CTL0 (SPI0_BASE + 0x00u)
#define SPI0_CTL1 (SPI0_BASE + 0x04u)
#define SPI0_STAT (SPI0_BASE + 0x08u)
#define SPI0_DATA (SPI0_BASE + 0x0Cu)

#define PIN_NSS (1u << 4) /* PA4 */
#define PIN_DC (1u << 5)  /* PA5 */
#define PIN_BLK (1u << 7) /* PA7 */
#define PIN_RES (1u << 1) /* PB1 */
#define PIN_LED (1u << 0) /* PB0 */

/* ST7735S commands (matching assets/parts/sitronix/vendor/display_st7735r.h). */
#define ST7735_RDDID 0x04u
#define ST7735_RDDST 0x09u
#define ST7735_SLEEP_OUT 0x11u
#define ST7735_DISP_ON 0x29u
#define ST7735_CASET 0x2Au
#define ST7735_RASET 0x2Bu
#define ST7735_RAMWR 0x2Cu
#define ST7735_RAMRD 0x2Eu
#define ST7735_MADCTL 0x36u
#define ST7735_COLMOD 0x3Au

#define GD32W515_CPU_HZ 25000000u
#define GD32W515_TICK_HZ 1000u

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void uart_putc(char c) {
  mmio_write(USART0_TDATA, (uint32_t)(uint8_t)c);
}

static void uart_puts(const char *s) {
  while (*s != '\0') {
    uart_putc(*s++);
  }
}

static void uart_put_hex8(uint8_t v) {
  static const char HEX[] = "0123456789ABCDEF";
  uart_putc(HEX[(v >> 4) & 0xFu]);
  uart_putc(HEX[v & 0xFu]);
}

static uint8_t spi_xfer(uint8_t tx) {
  while ((mmio_read(SPI0_STAT) & (1u << 1)) == 0u) {
  }
  mmio_write(SPI0_DATA, (uint32_t)tx);
  while ((mmio_read(SPI0_STAT) & (1u << 0)) == 0u) {
  }
  return (uint8_t)(mmio_read(SPI0_DATA) & 0xFFu);
}

static void lcd_cmd(uint8_t cmd) {
  mmio_write(GPIOA_BC, PIN_DC);
  (void)spi_xfer(cmd);
}

static void lcd_data_out(const uint8_t *buf, uint32_t len) {
  mmio_write(GPIOA_BOP, PIN_DC);
  for (uint32_t i = 0; i < len; ++i) {
    (void)spi_xfer(buf[i]);
  }
}

static void lcd_data_in(uint8_t *out, uint32_t len) {
  mmio_write(GPIOA_BOP, PIN_DC);
  for (uint32_t i = 0; i < len; ++i) {
    out[i] = spi_xfer(0x00u);
  }
}

static void lcd_set_window_0_1(void) {
  const uint8_t caset[4] = {0x00u, 0x00u, 0x00u, 0x01u};
  const uint8_t raset[4] = {0x00u, 0x00u, 0x00u, 0x00u};
  lcd_cmd(ST7735_CASET);
  lcd_data_out(caset, 4u);
  lcd_cmd(ST7735_RASET);
  lcd_data_out(raset, 4u);
}

static SemaphoreHandle_t g_spi_mutex = NULL;
static TaskHandle_t g_task_b_handle = NULL;

static const uint8_t kRoundPixels[3][4] = {
    {0xF8u, 0x00u, 0x07u, 0xE0u},
    {0x00u, 0x1Fu, 0xFFu, 0xE0u},
    {0xA5u, 0x5Au, 0x5Au, 0xA5u},
};

static void task_a(void *arg) {
  (void)arg;
  for (uint32_t r = 0; r < 3u; ++r) {
    (void)xSemaphoreTake(g_spi_mutex, portMAX_DELAY);
    mmio_write(GPIOA_BC, PIN_NSS);
    lcd_set_window_0_1();
    lcd_cmd(ST7735_RAMWR);
    lcd_data_out(kRoundPixels[r], 4u);
    mmio_write(GPIOA_BOP, PIN_NSS);
    /* Toggle board LED on PB0. */
    if ((r & 1u) != 0u) {
      mmio_write(GPIOB_BOP, PIN_LED);
    } else {
      mmio_write(GPIOB_BC, PIN_LED);
    }
    taskENTER_CRITICAL();
    uart_puts("TASK_A ROUND=");
    uart_putc((char)('0' + r));
    uart_puts(" PIX=");
    for (uint32_t i = 0; i < 4u; ++i) {
      uart_put_hex8(kRoundPixels[r][i]);
    }
    uart_putc('\n');
    taskEXIT_CRITICAL();
    (void)xSemaphoreGive(g_spi_mutex);
    if (g_task_b_handle != NULL) {
      (void)xTaskNotifyGive(g_task_b_handle);
    }
    vTaskDelay(2);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

static void task_b(void *arg) {
  (void)arg;
  for (uint32_t r = 0; r < 3u; ++r) {
    (void)ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    (void)xSemaphoreTake(g_spi_mutex, portMAX_DELAY);
    uint8_t id[3] = {0};
    uint8_t st[4] = {0};
    uint8_t rd[5] = {0};
    mmio_write(GPIOA_BC, PIN_NSS);
    lcd_cmd(ST7735_RDDID);
    lcd_data_in(id, 3u);
    lcd_cmd(ST7735_RDDST);
    lcd_data_in(st, 4u);
    lcd_set_window_0_1();
    lcd_cmd(ST7735_RAMRD);
    lcd_data_in(rd, 5u);
    mmio_write(GPIOA_BOP, PIN_NSS);

    taskENTER_CRITICAL();
    uart_puts("TASK_B ID=");
    for (uint32_t i = 0; i < 3u; ++i) {
      uart_put_hex8(id[i]);
    }
    uart_puts(" ST=");
    for (uint32_t i = 0; i < 4u; ++i) {
      uart_put_hex8(st[i]);
    }
    uart_puts(" RAM=");
    for (uint32_t i = 1; i < 5u; ++i) {
      uart_put_hex8(rd[i]);
    }
    uart_putc('\n');
    taskEXIT_CRITICAL();
    (void)xSemaphoreGive(g_spi_mutex);
    vTaskDelay(2);
  }
  for (;;) {
    vTaskDelay(100);
  }
}

extern uint32_t __stack_top;
extern uint32_t __data_load[], __data_start[], __data_end[], __bss_start[],
    __bss_end[];

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

static void default_handler(void) {
  for (;;) {
  }
}

int main(void) {
  /* Enable GPIOA/GPIOB and SPI0/USART0 clocks in RCU. */
  mmio_write(RCU_AHB1EN, 0x03u);
  mmio_write(RCU_APB2EN, 0x00005000u);

  mmio_write(USART0_CTL0, 0x09u); /* UEN | TEN */

  /* Configure PA4/PA5/PA7 and PB0/PB1 as outputs; deassert RES/NSS, enable BLK. */
  mmio_write(GPIOA_CTL, (1u << 8) | (1u << 10) | (1u << 14));
  mmio_write(GPIOB_CTL, (1u << 0) | (1u << 2));
  mmio_write(GPIOB_BOP, PIN_RES);
  mmio_write(GPIOA_BOP, PIN_NSS | PIN_BLK);

  /* SPI0 master, 8-bit, SWNSSEN=1/SWNSS=1, NSSDRV=0 */
  mmio_write(SPI0_CTL1, 0u);
  mmio_write(SPI0_CTL0, 0x0344u);

  /* Initialize ST7735S over 4-wire SPI. */
  mmio_write(GPIOA_BC, PIN_NSS);
  lcd_cmd(ST7735_SLEEP_OUT);
  const uint8_t colmod = 0x05u;
  lcd_cmd(ST7735_COLMOD);
  lcd_data_out(&colmod, 1u);
  const uint8_t madctl = 0xC8u;
  lcd_cmd(ST7735_MADCTL);
  lcd_data_out(&madctl, 1u);
  lcd_cmd(ST7735_DISP_ON);
  mmio_write(GPIOA_BOP, PIN_NSS);

  vPortConfigureSysTick(GD32W515_CPU_HZ, GD32W515_TICK_HZ);
  uart_puts("GD32W515_LCD_CM33_BOOT\n");

  g_spi_mutex = xSemaphoreCreateMutex();
  xTaskCreate(task_b, "task_b", 256, NULL, tskIDLE_PRIORITY + 1,
              &g_task_b_handle);
  xTaskCreate(task_a, "task_a", 256, NULL, tskIDLE_PRIORITY + 1, NULL);
  vTaskStartScheduler();
  for (;;) {
  }
  return 0;
}

__attribute__((noreturn)) void Reset_Handler(void) {
  size_t data_words =
      ((uintptr_t)__data_end - (uintptr_t)__data_start) / sizeof(uint32_t);
  for (size_t i = 0; i < data_words; i++) {
    __data_start[i] = __data_load[i];
  }
  size_t bss_words =
      ((uintptr_t)__bss_end - (uintptr_t)__bss_start) / sizeof(uint32_t);
  for (size_t i = 0; i < bss_words; i++) {
    __bss_start[i] = 0;
  }
  (void)main();
  for (;;) {
  }
}

__attribute__((section(".vectors"), used))
const void *const vectors[64] = {
    [0] = (const void *)&__stack_top,
    [1] = (const void *)Reset_Handler,
    [2] = (const void *)default_handler,
    [3] = (const void *)default_handler,
    [4] = (const void *)default_handler,
    [5] = (const void *)default_handler,
    [6] = (const void *)default_handler,
    [11] = (const void *)SVC_Handler,
    [14] = (const void *)PendSV_Handler,
    [15] = (const void *)SysTick_Handler,
};
