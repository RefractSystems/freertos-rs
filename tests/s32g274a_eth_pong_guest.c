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

#define PFE_BASE 0x44000000u
#define PFE_CLASS_TX_CTRL (PFE_BASE + 0x090004u)
#define PFE_CLASS_DAMACHASH_HOST_CMD_REG (PFE_BASE + 0x090420u)
#define PFE_CLASS_DAMACHASH_HOST_MAC_ADDR1_REG (PFE_BASE + 0x090424u)
#define PFE_CLASS_DAMACHASH_HOST_MAC_ADDR2_REG (PFE_BASE + 0x090428u)
#define PFE_CLASS_DAMACHASH_HOST_ENTRY_REG (PFE_BASE + 0x090438u)
#define PFE_HIF_RX_BDP_RD_LOW_CH0 (PFE_BASE + 0x09810Cu)
#define PFE_HIF_TX_BDP_RD_LOW_CH0 (PFE_BASE + 0x09811Cu)
#define PFE_HIF_TX_CH0_START (PFE_BASE + 0x098130u)
#define PFE_EMAC1_MAC_CONFIG (PFE_BASE + 0x0A0000u)
#define PFE_EMAC1_PKT_FILTER (PFE_BASE + 0x0A0008u)

#define PFE_RX_BD 0x20018000u
#define PFE_TX_BD 0x20018100u
#define PFE_RX_BUF 0x20019000u
#define PFE_TX_BUF 0x2001A000u
#define BD_RX_EMPTY (1u << 15)
#define BD_TX_READY (1u << 15)
#define BD_WRAP (1u << 13)
#define FRAME_LEN 60u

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

static void pfe_arm_rx(void) {
  mmio_write(PFE_RX_BD + 0u, PFE_RX_BUF);
  mmio_write(PFE_RX_BD + 4u, 0u);
  mmio_write(PFE_RX_BD + 8u, BD_RX_EMPTY | BD_WRAP);
  mmio_write(PFE_RX_BD + 12u, 0u);
  mmio_write(PFE_HIF_RX_BDP_RD_LOW_CH0, PFE_RX_BD);
}

static void pfe_init(void) {
  mmio_write(PFE_CLASS_DAMACHASH_HOST_MAC_ADDR1_REG, 0x02000000u);
  mmio_write(PFE_CLASS_DAMACHASH_HOST_MAC_ADDR2_REG, 0x00000001u);
  mmio_write(PFE_CLASS_DAMACHASH_HOST_ENTRY_REG, 0u);
  mmio_write(PFE_CLASS_DAMACHASH_HOST_CMD_REG, 2u);
  mmio_write(PFE_CLASS_TX_CTRL, 1u);
  mmio_write(PFE_EMAC1_MAC_CONFIG, 1u);
  mmio_write(PFE_EMAC1_PKT_FILTER, 1u);
  pfe_arm_rx();
}

static void eth_rx_task(void *arg) {
  (void)arg;
  for (;;) {
    uint32_t ctrl = mmio_read(PFE_RX_BD + 8u);
    if ((ctrl & BD_RX_EMPTY) == 0u) {
      const volatile uint8_t *rx = (const volatile uint8_t *)(uintptr_t)PFE_RX_BUF;
      const char *prefix = "PING_ETH_";
      int match = 1;
      for (int i = 0; i < 9; i++) {
        if (rx[14 + i] != (uint8_t)prefix[i]) {
          match = 0;
          break;
        }
      }
      if (match) {
        uint8_t round_ch = rx[23];
        (void)xQueueSend(g_ping_queue, &round_ch, 0);
      }
      pfe_arm_rx();
    }
    vTaskDelay(1);
  }
}

static void eth_pong_task(void *arg) {
  (void)arg;
  for (;;) {
    uint8_t round_ch = 0u;
    if (xQueueReceive(g_ping_queue, &round_ch, portMAX_DELAY) == pdTRUE) {
      volatile uint8_t *tx = (volatile uint8_t *)(uintptr_t)PFE_TX_BUF;
      const uint8_t dst[6] = {0x02u, 0x00u, 0x00u, 0x00u, 0x00u, 0x01u};
      const uint8_t src[6] = {0x02u, 0x00u, 0x00u, 0x00u, 0x00u, 0x02u};
      for (uint32_t i = 0; i < 6u; i++) {
        tx[i] = dst[i];
        tx[6u + i] = src[i];
      }
      tx[12] = 0x88u;
      tx[13] = 0xB5u;
      const char *reply = "PONG_ETH_";
      for (uint32_t i = 0; i < 9u; i++) {
        tx[14u + i] = (uint8_t)reply[i];
      }
      tx[23] = round_ch;
      for (uint32_t i = 24u; i < FRAME_LEN; i++) {
        tx[i] = 0u;
      }

      mmio_write(PFE_TX_BD + 0u, PFE_TX_BUF);
      mmio_write(PFE_TX_BD + 4u, 0u);
      mmio_write(PFE_TX_BD + 8u, BD_TX_READY | BD_WRAP);
      mmio_write(PFE_TX_BD + 12u, FRAME_LEN);
      mmio_write(PFE_HIF_TX_BDP_RD_LOW_CH0, PFE_TX_BD);
      mmio_write(PFE_HIF_TX_CH0_START, 1u);

      char msg[24] = "S32G274A_ETH_PONG_TX=0\n";
      msg[21] = (char)round_ch;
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
  pfe_init();
  vPortConfigureSysTick(400000000u, 1000u);
  uart_puts("S32G274A_ETH_C_BOOT\n");

  g_ping_queue = xQueueCreate(4, sizeof(uint8_t));
  (void)xTaskCreate(eth_rx_task, "ETH_RX", 256, NULL, 2, NULL);
  (void)xTaskCreate(eth_pong_task, "ETH_PONG", 256, NULL, 1, NULL);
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
