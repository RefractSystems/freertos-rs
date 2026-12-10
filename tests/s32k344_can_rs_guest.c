#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include <stdint.h>
#include <string.h>

#define LPUART2_BASE 0x40330000u
#define LPUART2_STAT (LPUART2_BASE + 0x14u)
#define LPUART2_CTRL (LPUART2_BASE + 0x18u)
#define LPUART2_DATA (LPUART2_BASE + 0x1Cu)
#define LPUART_STAT_TDRE (1u << 23)
#define LPUART_CTRL_TE (1u << 19)
#define LPUART_CTRL_RE (1u << 18)

#define FLEXCAN0_BASE 0x40304000u
#define FLEXCAN_MCR (FLEXCAN0_BASE + 0x00u)
#define FLEXCAN_RXMGMASK (FLEXCAN0_BASE + 0x10u)
#define FLEXCAN_IFLAG1 (FLEXCAN0_BASE + 0x30u)
#define FLEXCAN_MB0_CS (FLEXCAN0_BASE + 0x80u)
#define FLEXCAN_MB0_ID (FLEXCAN0_BASE + 0x84u)
#define FLEXCAN_MB0_DATA0 (FLEXCAN0_BASE + 0x88u)
#define FLEXCAN_MB1_CS (FLEXCAN0_BASE + 0x90u)
#define FLEXCAN_MB1_ID (FLEXCAN0_BASE + 0x94u)
#define FLEXCAN_MB1_DATA0 (FLEXCAN0_BASE + 0x98u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void lpuart2_init(void) {
  mmio_write(LPUART2_CTRL, LPUART_CTRL_TE | LPUART_CTRL_RE);
}

static void lpuart2_puts(const char *str) {
  taskENTER_CRITICAL();
  while (*str) {
    while ((mmio_read(LPUART2_STAT) & LPUART_STAT_TDRE) == 0) {
    }
    mmio_write(LPUART2_DATA, (uint32_t)(uint8_t)*str++);
  }
  taskEXIT_CRITICAL();
}

static QueueHandle_t g_rx_queue = NULL;

static void flexcan_init(void) {
  mmio_write(FLEXCAN_MCR, 0x0002000Fu); /* SRXDIS=1 (no self-rx), MAXMB=15 */
  mmio_write(FLEXCAN_RXMGMASK, 0x1FFFFFFFu);
  mmio_write(FLEXCAN_MB1_ID, (0x321u << 18));
  mmio_write(FLEXCAN_MB1_CS, 0x04000000u); /* RX_EMPTY */
}

static void can_rx_task(void *arg) {
  (void)arg;
  for (;;) {
    if ((mmio_read(FLEXCAN_IFLAG1) & (1u << 1)) != 0u) {
      uint32_t data0 = mmio_read(FLEXCAN_MB1_DATA0);
      mmio_write(FLEXCAN_IFLAG1, (1u << 1));
      mmio_write(FLEXCAN_MB1_CS, 0x04000000u);
      (void)xQueueSend(g_rx_queue, &data0, 0);
    }
    vTaskDelay(1);
  }
}

static void lpuart2_puts_hex(uint32_t v) {
  static const char hex[] = "0123456789ABCDEF";
  char buf[11];
  buf[0] = '0';
  buf[1] = 'x';
  for (int i = 0; i < 8; ++i) {
    buf[2 + i] = hex[(v >> ((7 - i) * 4)) & 0xFu];
  }
  buf[10] = '\0';
  lpuart2_puts(buf);
}

static void can_tx_task(void *arg) {
  (void)arg;
  /* Give ESP32-C6 TWAI a brief window to leave reset mode before sending. */
  vTaskDelay(3);

  mmio_write(FLEXCAN_MB0_ID, (0x123u << 18));
  mmio_write(FLEXCAN_MB0_DATA0, 0xDEADBEEFu);
  mmio_write(FLEXCAN_MB0_CS, 0x0C040000u); /* TX_DATA, DLC=4 */
  lpuart2_puts("S32K344_CAN_TX\n");

  uint32_t rx_word = 0u;
  BaseType_t ok = xQueueReceive(g_rx_queue, &rx_word, portMAX_DELAY);
  if (ok == pdTRUE && rx_word == 0xCAFEBABEu) {
    lpuart2_puts("S32K344_CAN_RX_OK\n");
  } else {
    lpuart2_puts("S32K344_CAN_RX_ERR ok=");
    lpuart2_puts_hex((uint32_t)ok);
    lpuart2_puts(" val=");
    lpuart2_puts_hex(rx_word);
    lpuart2_puts("\n");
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

  lpuart2_init();
  flexcan_init();
  vPortConfigureSysTick(160000000u, 1000u);

  g_rx_queue = xQueueCreate(4, sizeof(uint32_t));
  (void)xTaskCreate(can_rx_task, "CAN_RX", 256, NULL, 2, NULL);
  (void)xTaskCreate(can_tx_task, "CAN_TX", 256, NULL, 1, NULL);
  vTaskStartScheduler();

  for (;;) {
  }
}

void Default_Handler(void) {
  for (;;) {
    __asm volatile("wfi");
  }
}

extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void SysTick_Handler(void);

__attribute__((section(".vectors"))) const uint32_t vectors[16] = {
    0x20020000,
    (uint32_t)Reset_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    (uint32_t)Default_Handler,
    0,
    0,
    0,
    0,
    (uint32_t)SVC_Handler,
    (uint32_t)Default_Handler,
    0,
    (uint32_t)PendSV_Handler,
    (uint32_t)SysTick_Handler,
};
