#include <stdint.h>

extern int xTaskIncrementTick(void);
extern void vTaskSwitchContext(void);

#define SYSTIMER_BASE 0x6000A000UL
#define REG_SYSTIMER_CONF (SYSTIMER_BASE + 0x0000UL)
#define REG_SYSTIMER_UNIT0_LOAD_HI (SYSTIMER_BASE + 0x000CUL)
#define REG_SYSTIMER_UNIT0_LOAD_LO (SYSTIMER_BASE + 0x0010UL)
#define REG_SYSTIMER_TARGET0_HI (SYSTIMER_BASE + 0x001CUL)
#define REG_SYSTIMER_TARGET0_LO (SYSTIMER_BASE + 0x0020UL)
#define REG_SYSTIMER_TARGET0_CONF (SYSTIMER_BASE + 0x0034UL)
#define REG_SYSTIMER_COMP0_LOAD (SYSTIMER_BASE + 0x0050UL)
#define REG_SYSTIMER_UNIT0_LOAD (SYSTIMER_BASE + 0x005CUL)
#define REG_SYSTIMER_INT_ENA (SYSTIMER_BASE + 0x0064UL)
#define REG_SYSTIMER_INT_CLR (SYSTIMER_BASE + 0x006CUL)
#define REG_SYSTIMER_INT_ST (SYSTIMER_BASE + 0x0070UL)

#define CONF_TARGET0_WORK_EN (1UL << 24)
#define CONF_TIMER_UNIT0_WORK_EN (1UL << 30)
#define TARGET0_CONF_PERIOD_MODE (1UL << 30)

#define INTMTRX_BASE 0x60010000UL
#define REG_INTMTRX_SYSTIMER_TARGET0_MAP (INTMTRX_BASE + (57UL * 4UL))

#define SYSTIMER_CLOCK_HZ 16000000UL
#define TICK_RATE_HZ 100UL

static inline uint32_t mmio_read32(uint32_t addr) {
  return *(volatile uint32_t *)(uintptr_t)addr;
}

static inline void mmio_write32(uint32_t addr, uint32_t val) {
  *(volatile uint32_t *)(uintptr_t)addr = val;
}

void board_timer_init(void) {
  uint32_t ticks_per_tick = SYSTIMER_CLOCK_HZ / TICK_RATE_HZ;

  mmio_write32(REG_INTMTRX_SYSTIMER_TARGET0_MAP, 14);
  mmio_write32(REG_SYSTIMER_TARGET0_CONF,
               TARGET0_CONF_PERIOD_MODE | (ticks_per_tick & 0x03FFFFFFUL));
  mmio_write32(REG_SYSTIMER_TARGET0_LO, ticks_per_tick);
  mmio_write32(REG_SYSTIMER_TARGET0_HI, 0);
  mmio_write32(REG_SYSTIMER_COMP0_LOAD, 1);

  mmio_write32(REG_SYSTIMER_CONF,
               CONF_TARGET0_WORK_EN | CONF_TIMER_UNIT0_WORK_EN);
  mmio_write32(REG_SYSTIMER_INT_ENA, 1);

  mmio_write32(REG_SYSTIMER_UNIT0_LOAD_LO, 0);
  mmio_write32(REG_SYSTIMER_UNIT0_LOAD_HI, 0);
  mmio_write32(REG_SYSTIMER_UNIT0_LOAD, 1);

  __asm volatile("csrs mie, %0" : : "r"(1UL << 14));
}

void vPortExternalIrqDispatch(uint32_t mcause) {
  (void)mcause;
  if ((mmio_read32(REG_SYSTIMER_INT_ST) & 1UL) != 0) {
    mmio_write32(REG_SYSTIMER_INT_CLR, 1);
    (void)xTaskIncrementTick();
  }
}

#ifdef FREERTOS_C_ORACLE
void vPortSysTickHandler(void) {
  if ((mmio_read32(REG_SYSTIMER_INT_ST) & 1UL) != 0) {
    mmio_write32(REG_SYSTIMER_INT_CLR, 1);
    if (xTaskIncrementTick() != 0) {
      vTaskSwitchContext();
    }
  }
}
#endif
