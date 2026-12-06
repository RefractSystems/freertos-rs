#include "FreeRTOS.h"
#include "task.h"
#include "timers.h"

/* Forward function-call ABI used by timer_demo_guest.c to FreeRTOS-Kernel macros. */
BaseType_t xTimerStart_fn(TimerHandle_t xTimer, TickType_t xTicksToWait)
    __asm__("xTimerStart");
BaseType_t xTimerStop_fn(TimerHandle_t xTimer, TickType_t xTicksToWait)
    __asm__("xTimerStop");
BaseType_t xTimerReset_fn(TimerHandle_t xTimer, TickType_t xTicksToWait)
    __asm__("xTimerReset");
BaseType_t xTimerDelete_fn(TimerHandle_t xTimer, TickType_t xTicksToWait)
    __asm__("xTimerDelete");

BaseType_t xTimerStart_fn(TimerHandle_t xTimer, TickType_t xTicksToWait) {
  return xTimerStart(xTimer, xTicksToWait);
}

BaseType_t xTimerStop_fn(TimerHandle_t xTimer, TickType_t xTicksToWait) {
  return xTimerStop(xTimer, xTicksToWait);
}

BaseType_t xTimerReset_fn(TimerHandle_t xTimer, TickType_t xTicksToWait) {
  return xTimerReset(xTimer, xTicksToWait);
}

BaseType_t xTimerDelete_fn(TimerHandle_t xTimer, TickType_t xTicksToWait) {
  return xTimerDelete(xTimer, xTicksToWait);
}
