#ifndef TIMERS_H
#define TIMERS_H

#include "FreeRTOS.h"

#ifdef __cplusplus
extern "C" {
#endif

struct tmrTimerControl;
typedef struct tmrTimerControl *TimerHandle_t;
typedef void (*TimerCallbackFunction_t)(TimerHandle_t xTimer);

typedef struct xSTATIC_TIMER {
  void *pvDummy1[6];
} StaticTimer_t;

TimerHandle_t xTimerCreate(const char *pcTimerName,
                           TickType_t xTimerPeriodInTicks,
                           BaseType_t xAutoReload, void *pvTimerID,
                           TimerCallbackFunction_t pxCallbackFunction);

TimerHandle_t xTimerCreateStatic(const char *pcTimerName,
                                 TickType_t xTimerPeriodInTicks,
                                 BaseType_t xAutoReload, void *pvTimerID,
                                 TimerCallbackFunction_t pxCallbackFunction,
                                 StaticTimer_t *pxTimerBuffer);

BaseType_t xTimerStart(TimerHandle_t xTimer, TickType_t xTicksToWait);
BaseType_t xTimerStop(TimerHandle_t xTimer, TickType_t xTicksToWait);
BaseType_t xTimerReset(TimerHandle_t xTimer, TickType_t xTicksToWait);
BaseType_t xTimerDelete(TimerHandle_t xTimer, TickType_t xTicksToWait);
void *pvTimerGetTimerID(TimerHandle_t xTimer);

#ifdef __cplusplus
}
#endif

#endif /* TIMERS_H */
