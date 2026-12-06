//! C-ABI compatible `FreeRTOS` primitive types and status constants (`FreeRTOS` V11.1.0 parity).

use core::ffi::c_void;

pub type BaseType = i32;
pub type UBaseType = u32;
pub type TickType = u32;
pub type StackType = u32;
pub type EventBits = TickType;

pub type TaskFunction = Option<unsafe extern "C" fn(*mut c_void)>;

#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TaskHandle(pub *mut c_void);

#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QueueHandle(pub *mut c_void);

pub type SemaphoreHandle = QueueHandle;

#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EventGroupHandle(pub *mut c_void);

pub const PD_FALSE: BaseType = 0;
pub const PD_TRUE: BaseType = 1;
pub const PD_PASS: BaseType = PD_TRUE;
pub const PD_FAIL: BaseType = PD_FALSE;
pub const ERR_QUEUE_EMPTY: BaseType = 0;
pub const ERR_QUEUE_FULL: BaseType = 0;
pub const PORT_MAX_DELAY: TickType = TickType::MAX;

/// Static storage block matching `FreeRTOS` `StaticTask_t` alignment/size budget.
#[repr(C, align(8))]
pub struct StaticTask {
    pub opaque: [u32; 32],
}

/// Static storage block matching `FreeRTOS` `StaticQueue_t` / `StaticSemaphore_t` budget.
#[repr(C, align(8))]
pub struct StaticQueue {
    pub opaque: [u32; 24],
}

/// Static storage block matching `FreeRTOS` `StaticEventGroup_t` budget.
#[repr(C, align(8))]
pub struct StaticEventGroup {
    pub opaque: [u32; 8],
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    #[test]
    fn abi_constants_match_freertos() {
        assert_eq!(PD_FALSE, 0);
        assert_eq!(PD_TRUE, 1);
        assert_eq!(PD_PASS, 1);
        assert_eq!(PORT_MAX_DELAY, 0xFFFF_FFFF);
        assert_eq!(size_of::<BaseType>(), 4);
        assert_eq!(size_of::<TickType>(), 4);
        assert_eq!(align_of::<StaticTask>(), 8);
        assert_eq!(align_of::<StaticQueue>(), 8);
    }
}
