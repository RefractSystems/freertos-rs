//! `FreeRTOS` event groups state and wait/sync condition evaluation (`T-16774`).

use crate::types::EventBits;

pub const MAX_EVENT_GROUPS: usize = 16;
pub const EVENT_BITS_MASK: EventBits = 0x00FF_FFFF;

///Outcome of an event-group wait or sync attempt in `KernelState`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EventWaitOutcome {
    Satisfied(EventBits),
    Blocked,
}

/// Per-event-group state in the kernel arena.
#[derive(Copy, Clone, Debug)]
pub struct EventGroupEntry {
    pub active: bool,
    pub generation: u16,
    pub bits: EventBits,
}

impl EventGroupEntry {
    /// Creates a cleared, inactive [`EventGroupEntry`].
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            active: false,
            generation: 0,
            bits: 0,
        }
    }
}

/// Per-task wait metadata when blocked on an event group.
#[derive(Copy, Clone, Debug)]
pub struct EventWaiter {
    pub group_slot: usize,
    pub group_gen: u16,
    pub wait_bits: EventBits,
    pub wait_for_all: bool,
    pub clear_on_exit: bool,
}

/// Checks whether `current_bits` satisfies `wait_bits` under all/any semantics.
#[must_use]
pub const fn condition_met(
    current_bits: EventBits,
    wait_bits: EventBits,
    wait_for_all: bool,
) -> bool {
    if wait_bits == 0 {
        return false;
    }
    if wait_for_all {
        (current_bits & wait_bits) == wait_bits
    } else {
        (current_bits & wait_bits) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_condition_met_any_and_all() {
        assert!(!condition_met(0b111, 0, false));
        assert!(condition_met(0b010, 0b011, false));
        assert!(!condition_met(0b010, 0b011, true));
        assert!(condition_met(0b111, 0b011, true));
    }
}
