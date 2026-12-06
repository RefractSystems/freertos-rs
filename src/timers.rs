//! Safe `#![forbid(unsafe_code)]` software timer arena for `freertos-rs`.

#![forbid(unsafe_code)]

use crate::types::TickType;

/// Maximum number of software timers in the static kernel arena.
pub const MAX_TIMERS: usize = 16;

/// Arena-backed software timer slot.
#[derive(Copy, Clone, Debug)]
pub struct TimerSlot {
    pub occupied: bool,
    pub generation: u32,
    pub active: bool,
    pub auto_reload: bool,
    pub period_ticks: TickType,
    pub expiry_tick: TickType,
    pub timer_id: usize,
    pub callback_addr: usize,
}

impl TimerSlot {
    /// Creates an empty, unoccupied [`TimerSlot`].
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            occupied: false,
            generation: 1,
            active: false,
            auto_reload: false,
            period_ticks: 0,
            expiry_tick: 0,
            timer_id: 0,
            callback_addr: 0,
        }
    }
}
