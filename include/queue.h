#ifndef QUEUE_H
#define QUEUE_H

#include "FreeRTOS.h"

#ifdef __cplusplus
extern "C" {
#endif

#define queueSEND_TO_BACK ((BaseType_t)0)
#define queueSEND_TO_FRONT ((BaseType_t)1)
#define queueOVERWRITE ((BaseType_t)2)

#define queueQUEUE_TYPE_BASE ((uint8_t)0)
#define queueQUEUE_TYPE_MUTEX ((uint8_t)1)
#define queueQUEUE_TYPE_COUNTING_SEMAPHORE ((uint8_t)2)
#define queueQUEUE_TYPE_BINARY_SEMAPHORE ((uint8_t)3)
#define queueQUEUE_TYPE_RECURSIVE_MUTEX ((uint8_t)4)

QueueHandle_t xQueueGenericCreate(UBaseType_t uxQueueLength,
                                  UBaseType_t uxItemSize,
                                  uint8_t ucQueueType);

QueueHandle_t xQueueGenericCreateStatic(UBaseType_t uxQueueLength,
                                        UBaseType_t uxItemSize,
                                        uint8_t *pucQueueStorage,
                                        StaticQueue_t *pxStaticQueue,
                                        uint8_t ucQueueType);

BaseType_t xQueueGenericSend(QueueHandle_t xQueue, const void *pvItemToQueue,
                             TickType_t xTicksToWait,
                             BaseType_t xCopyPosition);

BaseType_t xQueueGenericSendFromISR(QueueHandle_t xQueue,
                                    const void *pvItemToQueue,
                                    BaseType_t *pxHigherPriorityTaskWoken,
                                    BaseType_t xCopyPosition);

BaseType_t xQueueReceive(QueueHandle_t xQueue, void *pvBuffer,
                         TickType_t xTicksToWait);

BaseType_t xQueueReceiveFromISR(QueueHandle_t xQueue, void *pvBuffer,
                                BaseType_t *pxHigherPriorityTaskWoken);

#define xQueueCreate(uxQueueLength, uxItemSize) \
  xQueueGenericCreate((uxQueueLength), (uxItemSize), queueQUEUE_TYPE_BASE)

#define xQueueCreateStatic(uxQueueLength, uxItemSize, pucQueueStorage, \
                           pxStaticQueue) \
  xQueueGenericCreateStatic((uxQueueLength), (uxItemSize), (pucQueueStorage), \
                            (pxStaticQueue), queueQUEUE_TYPE_BASE)

#define xQueueSend(xQueue, pvItemToQueue, xTicksToWait) \
  xQueueGenericSend((xQueue), (pvItemToQueue), (xTicksToWait), \
                    queueSEND_TO_BACK)

#define xQueueSendFromISR(xQueue, pvItemToQueue, pxHigherPriorityTaskWoken) \
  xQueueGenericSendFromISR((xQueue), (pvItemToQueue), \
                           (pxHigherPriorityTaskWoken), queueSEND_TO_BACK)

#ifdef __cplusplus
}
#endif

#endif /* QUEUE_H */
