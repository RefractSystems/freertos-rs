#include "FreeRTOS.h"
#include "task.h"

BaseType_t xTaskNotifyWait_fn(uint32_t ulBitsToClearOnEntry,
                              uint32_t ulBitsToClearOnExit,
                              uint32_t *pulNotificationValue,
                              TickType_t xTicksToWait)
    __asm__("xTaskNotifyWait");

BaseType_t xTaskNotifyWait_fn(uint32_t ulBitsToClearOnEntry,
                              uint32_t ulBitsToClearOnExit,
                              uint32_t *pulNotificationValue,
                              TickType_t xTicksToWait) {
  return xTaskNotifyWait(ulBitsToClearOnEntry, ulBitsToClearOnExit,
                         pulNotificationValue, xTicksToWait);
}
