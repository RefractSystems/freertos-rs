#ifndef SEMPHR_H
#define SEMPHR_H

#include "FreeRTOS.h"
#include "queue.h"

#ifdef __cplusplus
extern "C" {
#endif

QueueHandle_t xQueueCreateMutex(uint8_t ucQueueType);
BaseType_t xQueueSemaphoreTake(QueueHandle_t xQueue, TickType_t xTicksToWait);

#define xSemaphoreCreateBinary() \
  xQueueGenericCreate((UBaseType_t)1, (UBaseType_t)0, \
                      queueQUEUE_TYPE_BINARY_SEMAPHORE)

#define xSemaphoreCreateBinaryStatic(pxSemaphoreBuffer) \
  xQueueGenericCreateStatic((UBaseType_t)1, (UBaseType_t)0, NULL, \
                            (pxSemaphoreBuffer), \
                            queueQUEUE_TYPE_BINARY_SEMAPHORE)

#define xSemaphoreCreateMutex() xQueueCreateMutex(queueQUEUE_TYPE_MUTEX)

#define xSemaphoreTake(xSemaphore, xBlockTime) \
  xQueueSemaphoreTake((xSemaphore), (xBlockTime))

#define xSemaphoreGive(xSemaphore) \
  xQueueGenericSend((xSemaphore), NULL, (TickType_t)0, queueSEND_TO_BACK)

#define xSemaphoreGiveFromISR(xSemaphore, pxHigherPriorityTaskWoken) \
  xQueueGenericSendFromISR((xSemaphore), NULL, \
                           (pxHigherPriorityTaskWoken), queueSEND_TO_BACK)

#ifdef __cplusplus
}
#endif

#endif /* SEMPHR_H */
