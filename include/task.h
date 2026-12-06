#ifndef TASK_H
#define TASK_H

#include "FreeRTOS.h"

#ifdef __cplusplus
extern "C" {
#endif

#define tskIDLE_PRIORITY ((UBaseType_t)0)

BaseType_t xTaskCreate(TaskFunction_t pxTaskCode, const char *pcName,
                       uint16_t usStackDepth, void *pvParameters,
                       UBaseType_t uxPriority, TaskHandle_t *pxCreatedTask);

TaskHandle_t xTaskCreateStatic(TaskFunction_t pxTaskCode, const char *pcName,
                               uint32_t ulStackDepth, void *pvParameters,
                               UBaseType_t uxPriority,
                               StackType_t *puxStackBuffer,
                               StaticTask_t *pxTaskBuffer);

void vTaskDelete(TaskHandle_t xTaskToDelete);
void vTaskStartScheduler(void);
void vTaskDelay(TickType_t xTicksToDelay);
void vTaskDelayUntil(TickType_t *pxPreviousWakeTime,
                     TickType_t xTimeIncrement);
TickType_t xTaskGetTickCount(void);
void vTaskSuspend(TaskHandle_t xTaskToSuspend);
void vTaskResume(TaskHandle_t xTaskToResume);

typedef enum {
  eNoAction = 0,
  eSetBits,
  eIncrement,
  eSetValueWithOverwrite,
  eSetValueWithoutOverwrite
} eNotifyAction;

BaseType_t xTaskGenericNotify(TaskHandle_t xTaskToNotify,
                              UBaseType_t uxIndexToNotify, uint32_t ulValue,
                              eNotifyAction eAction,
                              uint32_t *pulPreviousNotificationValue);
BaseType_t xTaskGenericNotifyFromISR(TaskHandle_t xTaskToNotify,
                                     UBaseType_t uxIndexToNotify,
                                     uint32_t ulValue, eNotifyAction eAction,
                                     uint32_t *pulPreviousNotificationValue,
                                     BaseType_t *pxHigherPriorityTaskWoken);
BaseType_t xTaskNotifyWait(uint32_t ulBitsToClearOnEntry,
                           uint32_t ulBitsToClearOnExit,
                           uint32_t *pulNotificationValue,
                           TickType_t xTicksToWait);
uint32_t ulTaskGenericNotifyTake(UBaseType_t uxIndexToWaitOn,
                                 BaseType_t xClearCountOnExit,
                                 TickType_t xTicksToWait);
void vTaskGenericNotifyGiveFromISR(TaskHandle_t xTaskToNotify,
                                   UBaseType_t uxIndexToNotify,
                                   BaseType_t *pxHigherPriorityTaskWoken);

#define xTaskNotify(xTaskToNotify, ulValue, eAction)                           \
  xTaskGenericNotify((xTaskToNotify), 0, (ulValue), (eAction), NULL)
#define xTaskNotifyAndQuery(xTaskToNotify, ulValue, eAction, pulPrev)          \
  xTaskGenericNotify((xTaskToNotify), 0, (ulValue), (eAction), (pulPrev))
#define xTaskNotifyFromISR(xTaskToNotify, ulValue, eAction, pxWoken)           \
  xTaskGenericNotifyFromISR((xTaskToNotify), 0, (ulValue), (eAction), NULL,    \
                            (pxWoken))
#define xTaskNotifyGive(xTaskToNotify)                                         \
  xTaskGenericNotify((xTaskToNotify), 0, 0, eIncrement, NULL)
#define vTaskNotifyGiveFromISR(xTaskToNotify, pxWoken)                         \
  vTaskGenericNotifyGiveFromISR((xTaskToNotify), 0, (pxWoken))
#define ulTaskNotifyTake(xClearCountOnExit, xTicksToWait)                      \
  ulTaskGenericNotifyTake(0, (xClearCountOnExit), (xTicksToWait))

void vTaskEnterCritical(void);
void vTaskExitCritical(void);
void vPortYield(void);

#define taskENTER_CRITICAL() vTaskEnterCritical()
#define taskEXIT_CRITICAL() vTaskExitCritical()
#if defined(__riscv)
#define taskYIELD() __asm__ __volatile__("ecall" ::: "memory")
#else
#define taskYIELD()                                                            \
  do {                                                                         \
    *(volatile uint32_t *)0xE000ED04u = (1u << 28);                            \
    __asm__ __volatile__("dsb\n\tisb" ::: "memory");                           \
  } while (0)
#endif

#ifdef __cplusplus
}
#endif

#endif /* TASK_H */
