#include "FreeRTOS.h"
#include "task.h"

void vTaskEnterCritical_fn(void) __asm__("vTaskEnterCritical");
void vTaskExitCritical_fn(void) __asm__("vTaskExitCritical");
void vTaskDelayUntil_fn(TickType_t *pxPreviousWakeTime, TickType_t xTimeIncrement)
    __asm__("vTaskDelayUntil");

void vTaskEnterCritical_fn(void) { taskENTER_CRITICAL(); }

void vTaskExitCritical_fn(void) { taskEXIT_CRITICAL(); }

void vTaskDelayUntil_fn(TickType_t *pxPreviousWakeTime, TickType_t xTimeIncrement) {
  vTaskDelayUntil(pxPreviousWakeTime, xTimeIncrement);
}

#if (configSUPPORT_STATIC_ALLOCATION == 1)
static StaticTask_t g_idle_task_tcb;
static StackType_t g_idle_task_stack[configMINIMAL_STACK_SIZE];

void vApplicationGetIdleTaskMemory(StaticTask_t **ppxIdleTaskTCBBuffer,
                                   StackType_t **ppxIdleTaskStackBuffer,
                                   uint32_t *pulIdleTaskStackSize) {
  *ppxIdleTaskTCBBuffer = &g_idle_task_tcb;
  *ppxIdleTaskStackBuffer = g_idle_task_stack;
  *pulIdleTaskStackSize = configMINIMAL_STACK_SIZE;
}
#endif
