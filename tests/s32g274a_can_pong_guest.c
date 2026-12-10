#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include <stdint.h>

#define LINFLEXD0_BASE 0x401C8000u
#define REG_LINCR1 (*(volatile uint32_t *)(LINFLEXD0_BASE + 0x00u))
#define REG_UARTCR (*(volatile uint32_t *)(LINFLEXD0_BASE + 0x10u))
#define REG_UARTSR (*(volatile uint32_t *)(LINFLEXD0_BASE + 0x14u))
#define REG_BDRL (*(volatile uint8_t *)(LINFLEXD0_BASE + 0x38u))
#define LINCR1_INIT 0x01u
#define UARTCR_8N1_TX 0x13u
#define UARTSR_DTFTFF 0x02u

#define FLEXCAN0_BASE 0x401B4000u
#define FLEXCAN_MCR (FLEXCAN0_BASE + 0x00u)
#define FLEXCAN_RXMGMASK (FLEXCAN0_BASE + 0x10u)
#define FLEXCAN_IFLAG1 (FLEXCAN0_BASE + 0x30u)
#define FLEXCAN_MB0_CS (FLEXCAN0_BASE + 0x80u)
#define FLEXCAN_MB0_ID (FLEXCAN0_BASE + 0x84u)
#define FLEXCAN_MB0_DATA0 (FLEXCAN0_BASE + 0x88u)
#define FLEXCAN_MB0_DATA1 (FLEXCAN0_BASE + 0x8Cu)
#define FLEXCAN_MB1_CS (FLEXCAN0_BASE + 0x90u)
#define FLEXCAN_MB1_ID (FLEXCAN0_BASE + 0x94u)
#define FLEXCAN_MB1_DATA0 (FLEXCAN0_BASE + 0x98u)
#define FLEXCAN_MB1_DATA1 (FLEXCAN0_BASE + 0x9Cu)

#define PING_TAG 0x50494E47u
#define PONG_TAG 0x504F4E47u
#define SCB_CPACR (*(volatile uint32_t *)0xE000ED88u)

static inline void mmio_write(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}
static inline uint32_t mmio_read(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static void linflexd0_init(void) {
  REG_LINCR1 = LINCR1_INIT;
  REG_UARTCR = UARTCR_8N1_TX;
  REG_LINCR1 = 0u;
}

static void uart_puts(const char *str) {
  taskENTER_CRITICAL();
  while (*str) {
    REG_BDRL = (uint8_t)*str++;
    while ((REG_UARTSR & UARTSR_DTFTFF) == 0u) {
      __asm volatile("nop");
    }
    REG_UARTSR = UARTSR_DTFTFF;
  }
  taskEXIT_CRITICAL();
}

static QueueHandle_t g_ping_queue = NULL;

typedef struct {
  uint32_t d0;
  uint32_t d1;
} CanPayload;

static void flexcan_init(void) {
  mmio_write(FLEXCAN_MCR, 0x0002000Fu); /* SRXDIS=1, MAXMB=15 */
  mmio_write(FLEXCAN_RXMGMASK, 0x1FFFFFFFu);
  mmio_write(FLEXCAN_MB1_ID, (0x123u << 18));
  mmio_write(FLEXCAN_MB1_CS, 0x04000000u); /* RX_EMPTY */
}

static void can_rx_task(void *arg) {
  (void)arg;
  for (;;) {
    if ((mmio_read(FLEXCAN_IFLAG1) & (1u << 1)) != 0u) {
      CanPayload p;
      p.d0 = mmio_read(FLEXCAN_MB1_DATA0);
      p.d1 = mmio_read(FLEXCAN_MB1_DATA1);
      mmio_write(FLEXCAN_IFLAG1, (1u << 1));
      mmio_write(FLEXCAN_MB1_CS, 0x04000000u);
      (void)xQueueSend(g_ping_queue, &p, 0);
    }
    vTaskDelay(1);
  }
}

static void can_pong_task(void *arg) {
  (void)arg;
  for (;;) {
    CanPayload p = {0u, 0u};
    if (xQueueReceive(g_ping_queue, &p, portMAX_DELAY) == pdTRUE &&
        p.d0 == PING_TAG) {
      mmio_write(FLEXCAN_MB0_ID, (0x321u << 18));
      mmio_write(FLEXCAN_MB0_DATA0, PONG_TAG);
      mmio_write(FLEXCAN_MB0_DATA1, p.d1);
      mmio_write(FLEXCAN_MB0_CS, 0x0C080000u); /* TX_DATA, DLC=8 */
      char msg[24] = "S32G274A_CAN_PONG_TX=0\n";
      msg[21] = (char)('0' + (p.d1 & 0xFu));
      uart_puts(msg);
    }
  }
}

void Reset_Handler(void) {
  extern uint32_t __data_load__[], __data_start__[], __data_end__[];
  extern uint32_t __bss_start__[], __bss_end__[];

  uint32_t *src = __data_load__;
  for (uint32_t *dst = __data_start__; dst < __data_end__; ++dst, ++src) {
    *dst = *src;
  }
  for (uint32_t *bss = __bss_start__; bss < __bss_end__; ++bss) {
    *bss = 0u;
  }

  SCB_CPACR |= (0xFu << 20);
  __asm volatile("dsb");
  __asm volatile("isb");

  linflexd0_init();
  flexcan_init();
  vPortConfigureSysTick(400000000u, 1000u);
  uart_puts("S32G274A_CAN_C_BOOT\n");

  g_ping_queue = xQueueCreate(4, sizeof(CanPayload));
  (void)xTaskCreate(can_rx_task, "CAN_RX", 256, NULL, 2, NULL);
  (void)xTaskCreate(can_pong_task, "CAN_PONG", 256, NULL, 1, NULL);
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
