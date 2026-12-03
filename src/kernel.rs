//! Safe `#![forbid(unsafe_code)]` `FreeRTOS` kernel state arena, scheduler, and generational handles.
//!
//! `KernelState::new()` is dependency-injection friendly and can be instantiated
//! directly in host tests without any global state.

#![forbid(unsafe_code)]

use core::num::NonZeroU32;

use crate::list::{IndexList, ListId, ListNode, MAX_PRIORITIES, MAX_TASKS};
use crate::queue::{QueueKind, QueueOutcome, QueueSlot, MAX_QUEUES, MAX_QUEUE_BYTES};
use crate::types::TickType;

/// Maximum 24-bit generation value before wrapping back to `1`.
const MAX_GENERATION: u32 = 0x00FF_FFFF;

/// Canary word written at the bottom of each task stack for pre-switch overflow detection.
pub const STACK_CANARY: u32 = 0xDEAD_BEEF;

/// Minimum headroom (in bytes) required above `stack_base` before a `PendSV` frame push.
pub const MIN_SWITCH_HEADROOM_BYTES: usize = 64;

/// Errors returned loudly by [`KernelState`] operations (never silent fallbacks).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KernelError {
    /// Handle was zero (`NULL`), encoded an out-of-range slot, or had generation `0`.
    InvalidHandle,
    /// Handle refers to a slot that has since been deleted or reused.
    StaleHandle,
    /// All [`MAX_TASKS`] TCB slots are currently occupied.
    ArenaFull,
    /// Priority exceeds `MAX_PRIORITIES - 1`.
    InvalidPriority,
    /// No ready task exists to run.
    NoReadyTask,
    /// Operation requires an active current task.
    SchedulerNotStarted,
    /// Task is already in the suspended state.
    AlreadySuspended,
    /// Task is not currently suspended.
    NotSuspended,
    /// Queue or semaphore is full (cannot send without blocking).
    QueueFull,
    /// Queue or semaphore is empty (cannot receive/take without blocking).
    QueueEmpty,
    /// Invalid queue capacity or item size exceeds `MAX_QUEUE_BYTES`.
    InvalidQueueConfig,
    /// Task attempted to release a mutex it does not hold.
    NotMutexOwner,
}

/// 32-bit C-ABI compatible generational handle: `(gen_24 << 8) | (slot_8 + 1)`.
///
/// Encoding `slot + 1` in the low byte guarantees the raw `u32` is always non-zero,
/// so C `NULL` (`0`) is never a valid handle.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GenHandle(NonZeroU32);

impl GenHandle {
    /// Packs `(slot, gen)` into a non-zero 32-bit generational handle.
    #[must_use]
    pub fn pack(slot: usize, generation: u32) -> Option<Self> {
        if slot >= MAX_TASKS || !(1..=MAX_GENERATION).contains(&generation) {
            return None;
        }
        let slot_u32 = u32::try_from(slot).ok()?.checked_add(1)?;
        let raw = (generation << 8) | slot_u32;
        NonZeroU32::new(raw).map(Self)
    }

    /// Reconstructs a [`GenHandle`] from a raw 32-bit C-ABI value (`0` -> `Err(InvalidHandle)`).
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidHandle`] if `raw == 0` or encodes an invalid slot/generation.
    pub fn from_raw_u32(raw: u32) -> Result<Self, KernelError> {
        let nz = NonZeroU32::new(raw).ok_or(KernelError::InvalidHandle)?;
        let slot_plus_one = (raw & 0xFF) as usize;
        let generation = raw >> 8;
        if slot_plus_one == 0 || slot_plus_one > MAX_TASKS || generation == 0 {
            return Err(KernelError::InvalidHandle);
        }
        Ok(Self(nz))
    }

    /// Returns the raw non-zero 32-bit representation.
    #[must_use]
    pub const fn to_raw_u32(self) -> u32 {
        self.0.get()
    }

    /// Returns the zero-based arena slot index.
    #[must_use]
    pub const fn slot(self) -> usize {
        ((self.0.get() & 0xFF) as usize).saturating_sub(1)
    }

    /// Returns the 24-bit generation tag.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.0.get() >> 8
    }
}

/// Lifecycle state of a task slot in the kernel arena.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TaskState {
    Free,
    Ready,
    Delayed,
    OverflowDelayed,
    Suspended,
    Blocked,
}

/// Task Control Block metadata stored in [`KernelState`].
#[derive(Copy, Clone, Debug)]
pub struct TaskControlBlock {
    pub occupied: bool,
    pub generation: u32,
    pub name: [u8; 16],
    pub priority: u8,
    pub base_priority: u8,
    pub mutexes_held: u16,
    pub state: TaskState,
    pub entry: usize,
    pub arg: usize,
    pub stack_base: usize,
    pub stack_words: usize,
    pub stack_ptr: usize,
    pub heap_offset_u64: Option<usize>,
}

impl TaskControlBlock {
    const fn empty() -> Self {
        Self {
            occupied: false,
            generation: 1,
            name: [0; 16],
            priority: 0,
            base_priority: 0,
            mutexes_held: 0,
            state: TaskState::Free,
            entry: 0,
            arg: 0,
            stack_base: 0,
            stack_words: 0,
            stack_ptr: 0,
            heap_offset_u64: None,
        }
    }
}

/// Safe, arena-backed `FreeRTOS` scheduler state.
pub struct KernelState {
    tasks: [TaskControlBlock; MAX_TASKS],
    nodes: [ListNode; MAX_TASKS],
    queues: [QueueSlot; MAX_QUEUES],
    ready_lists: [IndexList; MAX_PRIORITIES],
    top_ready_priority_mask: u32,
    delayed_list: IndexList,
    overflow_delayed_list: IndexList,
    suspended_list: IndexList,
    current_task: Option<usize>,
    tick_count: TickType,
    scheduler_running: bool,
    critical_nesting: u32,
}

impl Default for KernelState {
    fn default() -> Self {
        Self::new()
    }
}

impl KernelState {
    /// Constructs a fresh, empty [`KernelState`] without touching any globals.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tasks: [TaskControlBlock::empty(); MAX_TASKS],
            nodes: [ListNode::new(); MAX_TASKS],
            queues: [QueueSlot::empty(); MAX_QUEUES],
            ready_lists: [IndexList::new(); MAX_PRIORITIES],
            top_ready_priority_mask: 0,
            delayed_list: IndexList::new(),
            overflow_delayed_list: IndexList::new(),
            suspended_list: IndexList::new(),
            current_task: None,
            tick_count: 0,
            scheduler_running: false,
            critical_nesting: 0,
        }
    }

    /// Creates a task in the arena and links it into the ready list for `priority`.
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidPriority`] or [`KernelError::ArenaFull`].
    pub fn create_task(
        &mut self,
        name: &[u8],
        priority: u8,
        entry: usize,
        arg: usize,
        stack_base: usize,
        stack_words: usize,
    ) -> Result<GenHandle, KernelError> {
        if usize::from(priority) >= MAX_PRIORITIES {
            return Err(KernelError::InvalidPriority);
        }

        let slot = self
            .tasks
            .iter()
            .position(|t| !t.occupied)
            .ok_or(KernelError::ArenaFull)?;

        let generation = self.tasks.get(slot).map_or(1, |t| t.generation);
        let mut copied_name = [0u8; 16];
        let copy_len = name.len().min(copied_name.len());
        if let (Some(dst), Some(src)) = (copied_name.get_mut(..copy_len), name.get(..copy_len)) {
            dst.copy_from_slice(src);
        }

        if let Some(tcb) = self.tasks.get_mut(slot) {
            *tcb = TaskControlBlock {
                occupied: true,
                generation,
                name: copied_name,
                priority,
                base_priority: priority,
                mutexes_held: 0,
                state: TaskState::Ready,
                entry,
                arg,
                stack_base,
                stack_words,
                stack_ptr: stack_base,
                heap_offset_u64: None,
            };
        }
        if let Some(node) = self.nodes.get_mut(slot) {
            *node = ListNode::new();
        }
        self.link_ready(slot, priority);

        GenHandle::pack(slot, generation).ok_or(KernelError::InvalidHandle)
    }

    /// Resolves a [`GenHandle`] to its arena slot, rejecting stale or invalid handles.
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidHandle`] or [`KernelError::StaleHandle`].
    pub fn resolve_task(&self, handle: GenHandle) -> Result<usize, KernelError> {
        let slot = handle.slot();
        let tcb = self.tasks.get(slot).ok_or(KernelError::InvalidHandle)?;
        if !tcb.occupied || tcb.generation != handle.generation() {
            return Err(KernelError::StaleHandle);
        }
        Ok(slot)
    }

    /// Deletes a task by handle (or the current task if `handle` is `None`), bumping
    /// the slot's generation so any existing handle becomes stale.
    ///
    /// # Errors
    /// Returns [`KernelError::StaleHandle`], [`KernelError::InvalidHandle`], or
    /// [`KernelError::SchedulerNotStarted`].
    pub fn delete_task(&mut self, handle: Option<GenHandle>) -> Result<(), KernelError> {
        let slot = match handle {
            Some(h) => self.resolve_task(h)?,
            None => self.current_task.ok_or(KernelError::SchedulerNotStarted)?,
        };

        self.unlink_current_list(slot);
        if let Some(tcb) = self.tasks.get_mut(slot) {
            let next_gen = if tcb.generation >= MAX_GENERATION {
                1
            } else {
                tcb.generation.saturating_add(1)
            };
            tcb.occupied = false;
            tcb.state = TaskState::Free;
            tcb.generation = next_gen;
        }

        if self.current_task == Some(slot) {
            self.current_task = self.pick_highest_ready_slot();
        }
        Ok(())
    }

    /// Starts the scheduler by selecting the highest-priority ready task.
    ///
    /// # Errors
    /// Returns [`KernelError::NoReadyTask`] if no ready task exists.
    pub fn start_scheduler(&mut self) -> Result<GenHandle, KernelError> {
        let slot = self
            .pick_highest_ready_slot()
            .ok_or(KernelError::NoReadyTask)?;
        self.current_task = Some(slot);
        self.scheduler_running = true;
        let generation = self.tasks.get(slot).map_or(1, |t| t.generation);
        GenHandle::pack(slot, generation).ok_or(KernelError::InvalidHandle)
    }

    /// Selects the next task to run: highest non-empty priority, rotating FIFO round-robin
    /// if the current task is still ready at that same priority.
    pub fn select_next_task(&mut self) -> Option<GenHandle> {
        let highest_prio = self.highest_ready_priority()?;
        let prio_idx = usize::from(highest_prio);

        let should_rotate = self.current_task.is_some_and(|cur_slot| {
            let is_ready = self.tasks.get(cur_slot).is_some_and(|t| {
                t.occupied && t.state == TaskState::Ready && t.priority == highest_prio
            });
            let is_front = self
                .ready_lists
                .get(prio_idx)
                .is_some_and(|l| l.peek_front() == Some(cur_slot));
            is_ready && is_front
        });
        if let Some(list) = self.ready_lists.get_mut(prio_idx).filter(|_| should_rotate) {
            list.rotate_front_to_back(&mut self.nodes, ListId::Ready(highest_prio));
        }

        let next_slot = self.ready_lists.get(prio_idx)?.peek_front()?;
        self.current_task = Some(next_slot);
        let generation = self.tasks.get(next_slot)?.generation;
        GenHandle::pack(next_slot, generation)
    }

    /// Delays the current task for `ticks` ticks (`0` yields via round-robin rotation).
    ///
    /// # Errors
    /// Returns [`KernelError::SchedulerNotStarted`] if no task is currently running.
    pub fn delay_current(&mut self, ticks: TickType) -> Result<(), KernelError> {
        let slot = self.current_task.ok_or(KernelError::SchedulerNotStarted)?;
        if ticks == 0 {
            let Some(tcb) = self.tasks.get(slot) else {
                return Err(KernelError::InvalidHandle);
            };
            let prio = tcb.priority;
            let prio_idx = usize::from(prio);
            let is_ready = tcb.state == TaskState::Ready;
            if let Some(list) = self
                .ready_lists
                .get_mut(prio_idx)
                .filter(|l| is_ready && l.peek_front() == Some(slot))
            {
                list.rotate_front_to_back(&mut self.nodes, ListId::Ready(prio));
                self.current_task = self.pick_highest_ready_slot();
            }
            return Ok(());
        }

        let wake_tick = self.tick_count.wrapping_add(ticks);
        self.unlink_current_list(slot);
        if wake_tick < self.tick_count {
            if let Some(tcb) = self.tasks.get_mut(slot) {
                tcb.state = TaskState::OverflowDelayed;
            }
            self.overflow_delayed_list.insert_sorted(
                &mut self.nodes,
                slot,
                ListId::OverflowDelayed,
                wake_tick,
            );
        } else {
            if let Some(tcb) = self.tasks.get_mut(slot) {
                tcb.state = TaskState::Delayed;
            }
            self.delayed_list
                .insert_sorted(&mut self.nodes, slot, ListId::Delayed, wake_tick);
        }

        self.current_task = self.pick_highest_ready_slot();
        Ok(())
    }

    /// Advances the tick counter by 1, swapping delayed/overflow-delayed lists on wrap-around
    /// and waking all tasks whose wake tick has arrived. Returns `true` if preemption is needed.
    pub fn advance_tick(&mut self) -> bool {
        self.tick_count = self.tick_count.wrapping_add(1);
        if self.tick_count == 0 {
            core::mem::swap(&mut self.delayed_list, &mut self.overflow_delayed_list);
            let mut cur = self.delayed_list.peek_front();
            while let Some(idx) = cur {
                if let Some(node) = self.nodes.get_mut(idx) {
                    node.list_id = Some(ListId::Delayed);
                    cur = node.next;
                } else {
                    break;
                }
                if let Some(tcb) = self.tasks.get_mut(idx) {
                    tcb.state = TaskState::Delayed;
                }
            }
        }

        let mut woke_higher_or_equal = false;
        while let Some(front) = self.delayed_list.peek_front() {
            let sort_key = self.nodes.get(front).map_or(TickType::MAX, |n| n.sort_key);
            if sort_key > self.tick_count {
                break;
            }
            self.delayed_list.pop_front(&mut self.nodes);
            let prio = self.tasks.get(front).map_or(0, |t| {
                // Handled below via mutable borrow.
                t.priority
            });
            if let Some(tcb) = self.tasks.get_mut(front) {
                tcb.state = TaskState::Ready;
            }
            self.link_ready(front, prio);
            if let Some(cur) = self.current_task {
                let cur_prio = self.tasks.get(cur).map_or(0, |t| t.priority);
                if prio >= cur_prio {
                    woke_higher_or_equal = true;
                }
            } else {
                woke_higher_or_equal = true;
            }
        }
        let should_slice = self.scheduler_running
            && self.highest_ready_priority().is_some_and(|p| {
                self.ready_lists
                    .get(usize::from(p))
                    .is_some_and(|l| l.len() > 1)
            });
        if should_slice {
            woke_higher_or_equal = true;
        }
        woke_higher_or_equal
    }

    /// Sets `stack_ptr` and optional `heap_offset_u64` for a newly created task.
    pub fn set_task_stack(
        &mut self,
        handle: GenHandle,
        stack_ptr: usize,
        heap_offset: Option<usize>,
    ) {
        if let Some(tcb) = self
            .resolve_task(handle)
            .ok()
            .and_then(|slot| self.tasks.get_mut(slot))
        {
            tcb.stack_ptr = stack_ptr;
            tcb.heap_offset_u64 = heap_offset;
        }
    }

    /// Returns the `heap_offset_u64` for `handle` (or `current_task` if `None`), if any.
    #[must_use]
    pub fn task_heap_offset(&self, handle: Option<GenHandle>) -> Option<usize> {
        let slot = match handle {
            Some(h) => self.resolve_task(h).ok()?,
            None => self.current_task?,
        };
        self.tasks.get(slot).and_then(|t| t.heap_offset_u64)
    }

    /// Returns a raw pointer to the current task's `stack_ptr` field for the context-switch port.
    pub fn current_stack_ptr_mut(&mut self) -> Option<*mut usize> {
        let slot = self.current_task?;
        self.tasks
            .get_mut(slot)
            .map(|tcb| core::ptr::from_mut(&mut tcb.stack_ptr))
    }

    /// Checks whether `current_sp` for `slot` stays within `[stack_base + 64, stack_end]`.
    #[must_use]
    pub fn check_stack_bounds(&self, slot: usize, current_sp: usize) -> bool {
        let Some(tcb) = self.tasks.get(slot) else {
            return false;
        };
        if tcb.stack_base == 0 || tcb.stack_words == 0 {
            return true;
        }
        let stack_end = tcb
            .stack_base
            .saturating_add(tcb.stack_words.saturating_mul(4));
        let min_sp = tcb.stack_base.saturating_add(MIN_SWITCH_HEADROOM_BYTES);
        current_sp >= min_sp && current_sp <= stack_end
    }

    /// Checks stack bounds and returns `(stack_base, bounds_ok)` for the current task.
    #[must_use]
    pub fn current_stack_check_info(&self) -> Option<(usize, bool)> {
        let slot = self.current_task?;
        let tcb = self.tasks.get(slot)?;
        let ok = self.check_stack_bounds(slot, tcb.stack_ptr);
        Some((tcb.stack_base, ok))
    }

    /// Checks `current_sp` against the task owning `sp_ptr` (i.e. `CURRENT_TCB_SP_PTR`)
    /// before a context-switch frame push, returning `(handle, stack_base, bounds_ok)`.
    #[must_use]
    pub fn stack_guard_info_for_sp_ptr(
        &self,
        sp_ptr: usize,
        current_sp: usize,
    ) -> Option<(GenHandle, usize, bool)> {
        let slot = self
            .tasks
            .iter()
            .position(|t| t.occupied && core::ptr::addr_of!(t.stack_ptr) as usize == sp_ptr)
            .or(self.current_task)?;
        let tcb = self.tasks.get(slot)?;
        let handle = GenHandle::pack(slot, tcb.generation)?;
        let ok = self.check_stack_bounds(slot, current_sp);
        Some((handle, tcb.stack_base, ok))
    }

    /// Suspends the specified task (or current task when `handle` is `None`).
    ///
    /// # Errors
    /// Returns [`KernelError`] if the handle is invalid/stale or already suspended.
    pub fn suspend_task(&mut self, handle: Option<GenHandle>) -> Result<(), KernelError> {
        let slot = match handle {
            Some(h) => self.resolve_task(h)?,
            None => self.current_task.ok_or(KernelError::SchedulerNotStarted)?,
        };
        if self.tasks.get(slot).map(|t| t.state) == Some(TaskState::Suspended) {
            return Err(KernelError::AlreadySuspended);
        }
        self.unlink_current_list(slot);
        if let Some(tcb) = self.tasks.get_mut(slot) {
            tcb.state = TaskState::Suspended;
        }
        self.suspended_list
            .push_back(&mut self.nodes, slot, ListId::Suspended);
        if self.current_task == Some(slot) {
            self.current_task = self.pick_highest_ready_slot();
        }
        Ok(())
    }

    /// Resumes a suspended task back to its ready list.
    ///
    /// # Errors
    /// Returns [`KernelError`] if the handle is invalid/stale or not suspended.
    pub fn resume_task(&mut self, handle: GenHandle) -> Result<(), KernelError> {
        let slot = self.resolve_task(handle)?;
        if self.tasks.get(slot).map(|t| t.state) != Some(TaskState::Suspended) {
            return Err(KernelError::NotSuspended);
        }
        self.suspended_list
            .remove(&mut self.nodes, slot, ListId::Suspended);
        let prio = if let Some(tcb) = self.tasks.get_mut(slot) {
            tcb.state = TaskState::Ready;
            tcb.priority
        } else {
            return Err(KernelError::InvalidHandle);
        };
        self.link_ready(slot, prio);
        Ok(())
    }

    /// Returns the current tick count.
    #[must_use]
    pub const fn tick_count(&self) -> TickType {
        self.tick_count
    }

    /// Sets the tick count (for deterministic wrap-around testing).
    pub fn set_tick_count_for_test(&mut self, tick: TickType) {
        self.tick_count = tick;
    }

    /// Returns the currently running task handle, if any.
    #[must_use]
    pub fn current_handle(&self) -> Option<GenHandle> {
        let slot = self.current_task?;
        let tcb = self.tasks.get(slot)?;
        if tcb.occupied {
            GenHandle::pack(slot, tcb.generation)
        } else {
            None
        }
    }

    /// Increments critical-section nesting depth.
    pub fn enter_critical(&mut self) {
        self.critical_nesting = self.critical_nesting.saturating_add(1);
    }

    /// Decrements critical-section nesting depth.
    pub fn exit_critical(&mut self) {
        self.critical_nesting = self.critical_nesting.saturating_sub(1);
    }

    /// Returns a read-only reference to a TCB by handle.
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidHandle`] or [`KernelError::StaleHandle`].
    pub fn task_info(&self, handle: GenHandle) -> Result<&TaskControlBlock, KernelError> {
        let slot = self.resolve_task(handle)?;
        self.tasks.get(slot).ok_or(KernelError::InvalidHandle)
    }

    fn highest_ready_priority(&self) -> Option<u8> {
        if self.top_ready_priority_mask == 0 {
            None
        } else {
            let lz = u8::try_from(self.top_ready_priority_mask.leading_zeros()).ok()?;
            31u8.checked_sub(lz)
        }
    }

    fn pick_highest_ready_slot(&self) -> Option<usize> {
        let prio = self.highest_ready_priority()?;
        self.ready_lists.get(usize::from(prio))?.peek_front()
    }

    fn link_ready(&mut self, slot: usize, prio: u8) {
        if let Some(list) = self.ready_lists.get_mut(usize::from(prio)) {
            list.push_back(&mut self.nodes, slot, ListId::Ready(prio));
            self.top_ready_priority_mask |= 1u32 << prio;
        }
    }

    fn unlink_current_list(&mut self, slot: usize) {
        let Some(list_id) = self.nodes.get(slot).and_then(|n| n.list_id) else {
            return;
        };
        match list_id {
            ListId::Ready(prio) => {
                if let Some(list) = self.ready_lists.get_mut(usize::from(prio)) {
                    list.remove(&mut self.nodes, slot, ListId::Ready(prio));
                    if list.is_empty() {
                        self.top_ready_priority_mask &= !(1u32 << prio);
                    }
                }
            }
            ListId::Delayed => {
                self.delayed_list
                    .remove(&mut self.nodes, slot, ListId::Delayed);
            }
            ListId::OverflowDelayed => {
                self.overflow_delayed_list
                    .remove(&mut self.nodes, slot, ListId::OverflowDelayed);
            }
            ListId::Suspended => {
                self.suspended_list
                    .remove(&mut self.nodes, slot, ListId::Suspended);
            }
            ListId::WaitSend(q_idx) => {
                if let Some(q) = self.queues.get_mut(usize::from(q_idx)) {
                    q.wait_send
                        .remove(&mut self.nodes, slot, ListId::WaitSend(q_idx));
                }
            }
            ListId::WaitReceive(q_idx) => {
                if let Some(q) = self.queues.get_mut(usize::from(q_idx)) {
                    q.wait_recv
                        .remove(&mut self.nodes, slot, ListId::WaitReceive(q_idx));
                }
            }
        }
    }

    /// Returns the currently running task slot index, if any.
    #[must_use]
    pub const fn current_slot(&self) -> Option<usize> {
        self.current_task
    }

    /// Creates a standard `FreeRTOS` FIFO queue (`QueueKind::Base`).
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidQueueConfig`] or [`KernelError::ArenaFull`].
    pub fn create_queue(
        &mut self,
        capacity: usize,
        item_size: usize,
    ) -> Result<GenHandle, KernelError> {
        self.create_queue_with_kind(capacity, item_size, QueueKind::Base)
    }

    /// Creates a `FreeRTOS` binary semaphore (empty initially, 1-slot, 0-byte items).
    ///
    /// # Errors
    /// Returns [`KernelError::ArenaFull`].
    pub fn create_binary_semaphore(&mut self) -> Result<GenHandle, KernelError> {
        self.create_queue_with_kind(1, 0, QueueKind::BinarySemaphore)
    }

    /// Creates a `FreeRTOS` priority-inheritance mutex (available initially).
    ///
    /// # Errors
    /// Returns [`KernelError::ArenaFull`].
    pub fn create_mutex(&mut self) -> Result<GenHandle, KernelError> {
        self.create_queue_with_kind(1, 0, QueueKind::Mutex)
    }

    /// Creates a queue/semaphore/mutex of the given [`QueueKind`].
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidQueueConfig`] or [`KernelError::ArenaFull`].
    pub fn create_queue_with_kind(
        &mut self,
        capacity: usize,
        item_size: usize,
        kind: QueueKind,
    ) -> Result<GenHandle, KernelError> {
        if capacity == 0 {
            return Err(KernelError::InvalidQueueConfig);
        }
        let total_bytes = capacity
            .checked_mul(item_size)
            .ok_or(KernelError::InvalidQueueConfig)?;
        if total_bytes > MAX_QUEUE_BYTES {
            return Err(KernelError::InvalidQueueConfig);
        }

        let slot = self
            .queues
            .iter()
            .position(|q| !q.occupied)
            .ok_or(KernelError::ArenaFull)?;

        let generation = self.queues.get(slot).map_or(1, |q| q.generation);
        let initial_len = usize::from(kind == QueueKind::Mutex);
        if let Some(q) = self.queues.get_mut(slot) {
            *q = QueueSlot {
                occupied: true,
                generation,
                kind,
                capacity,
                item_size,
                len: initial_len,
                head: 0,
                tail: 0,
                buffer: [0; MAX_QUEUE_BYTES],
                wait_send: IndexList::new(),
                wait_recv: IndexList::new(),
                mutex_holder: None,
            };
        }
        GenHandle::pack(slot, generation).ok_or(KernelError::InvalidHandle)
    }

    /// Resolves a queue [`GenHandle`] to its arena slot.
    ///
    /// # Errors
    /// Returns [`KernelError::InvalidHandle`] or [`KernelError::StaleHandle`].
    pub fn resolve_queue(&self, handle: GenHandle) -> Result<usize, KernelError> {
        let slot = handle.slot();
        let q = self.queues.get(slot).ok_or(KernelError::InvalidHandle)?;
        if !q.occupied || q.generation != handle.generation() {
            return Err(KernelError::StaleHandle);
        }
        Ok(slot)
    }

    /// Sends an item to a queue or gives a semaphore/mutex from task context.
    ///
    /// # Errors
    /// Returns [`KernelError`] on invalid/stale handle, item size mismatch, or full queue.
    pub fn queue_send(
        &mut self,
        handle: GenHandle,
        item: &[u8],
        timeout: TickType,
        send_to_front: bool,
    ) -> Result<QueueOutcome, KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let kind = self.queues.get(q_slot).map(|q| q.kind);
        if kind == Some(QueueKind::Mutex) {
            let cur = self.current_task.ok_or(KernelError::SchedulerNotStarted)?;
            self.give_mutex_for_slot(handle, cur)?;
            return Ok(QueueOutcome::Completed);
        }

        let item_size = self.queues.get(q_slot).map_or(0, |q| q.item_size);
        if item.len() != item_size {
            return Err(KernelError::InvalidQueueConfig);
        }

        let is_full = self.queues.get(q_slot).is_none_or(|q| q.len >= q.capacity);
        if is_full {
            if timeout == 0 {
                return Err(KernelError::QueueFull);
            }
            let cur = self.current_task.ok_or(KernelError::SchedulerNotStarted)?;
            self.block_current_on_queue_send(cur, q_slot)?;
            return Ok(QueueOutcome::Blocked);
        }

        self.push_queue_item(q_slot, item, send_to_front);
        let _woken: bool = self.wake_highest_queue_waiter(q_slot, false);
        Ok(QueueOutcome::Completed)
    }

    /// Non-blocking ISR send; returns `true` if a higher-priority task was woken.
    ///
    /// # Errors
    /// Returns [`KernelError`] on invalid/stale handle, item size mismatch, or full queue.
    pub fn queue_send_from_isr(
        &mut self,
        handle: GenHandle,
        item: &[u8],
        send_to_front: bool,
    ) -> Result<bool, KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let item_size = self.queues.get(q_slot).map_or(0, |q| q.item_size);
        if item.len() != item_size {
            return Err(KernelError::InvalidQueueConfig);
        }
        let is_full = self.queues.get(q_slot).is_none_or(|q| q.len >= q.capacity);
        if is_full {
            return Err(KernelError::QueueFull);
        }
        self.push_queue_item(q_slot, item, send_to_front);
        Ok(self.wake_highest_queue_waiter(q_slot, false))
    }

    /// Receives an item from a queue or takes a semaphore from task context.
    ///
    /// # Errors
    /// Returns [`KernelError`] on invalid/stale handle, buffer size mismatch, or empty queue.
    pub fn queue_receive(
        &mut self,
        handle: GenHandle,
        buf: &mut [u8],
        timeout: TickType,
    ) -> Result<QueueOutcome, KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let kind = self.queues.get(q_slot).map(|q| q.kind);
        if kind == Some(QueueKind::Mutex) {
            return self.take_mutex(handle, timeout);
        }

        let item_size = self.queues.get(q_slot).map_or(0, |q| q.item_size);
        if buf.len() != item_size {
            return Err(KernelError::InvalidQueueConfig);
        }

        let is_empty = self.queues.get(q_slot).is_none_or(|q| q.len == 0);
        if is_empty {
            if timeout == 0 {
                return Err(KernelError::QueueEmpty);
            }
            let cur = self.current_task.ok_or(KernelError::SchedulerNotStarted)?;
            self.block_current_on_queue_recv(cur, q_slot)?;
            return Ok(QueueOutcome::Blocked);
        }

        self.pop_queue_item(q_slot, buf);
        let _woken: bool = self.wake_highest_queue_waiter(q_slot, true);
        Ok(QueueOutcome::Completed)
    }

    /// Non-blocking ISR receive; returns `true` if a higher-priority task was woken.
    ///
    /// # Errors
    /// Returns [`KernelError`] on invalid/stale handle, buffer size mismatch, or empty queue.
    pub fn queue_receive_from_isr(
        &mut self,
        handle: GenHandle,
        buf: &mut [u8],
    ) -> Result<bool, KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let item_size = self.queues.get(q_slot).map_or(0, |q| q.item_size);
        if buf.len() != item_size {
            return Err(KernelError::InvalidQueueConfig);
        }
        let is_empty = self.queues.get(q_slot).is_none_or(|q| q.len == 0);
        if is_empty {
            return Err(KernelError::QueueEmpty);
        }
        self.pop_queue_item(q_slot, buf);
        Ok(self.wake_highest_queue_waiter(q_slot, true))
    }

    /// Acquires a priority-inheritance mutex for the current task.
    ///
    /// # Errors
    /// Returns [`KernelError`] on invalid/stale handle, non-mutex queue, or empty/blocked with `timeout == 0`.
    pub fn take_mutex(
        &mut self,
        handle: GenHandle,
        timeout: TickType,
    ) -> Result<QueueOutcome, KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let cur = self.current_task.ok_or(KernelError::SchedulerNotStarted)?;
        let holder = {
            let q = self.queues.get(q_slot).ok_or(KernelError::InvalidHandle)?;
            if q.kind != QueueKind::Mutex {
                return Err(KernelError::InvalidQueueConfig);
            }
            q.mutex_holder
        };

        if let Some(holder_slot) = holder {
            if timeout == 0 {
                return Err(KernelError::QueueEmpty);
            }
            let cur_prio = self.tasks.get(cur).map_or(0, |t| t.priority);
            let holder_prio = self.tasks.get(holder_slot).map_or(0, |t| t.priority);
            if holder_prio < cur_prio {
                self.set_effective_priority(holder_slot, cur_prio);
            }
            self.block_current_on_queue_recv(cur, q_slot)?;
            return Ok(QueueOutcome::Blocked);
        }

        if let Some(q) = self.queues.get_mut(q_slot) {
            q.mutex_holder = Some(cur);
            q.len = 0;
        }
        if let Some(tcb) = self.tasks.get_mut(cur) {
            tcb.mutexes_held = tcb.mutexes_held.saturating_add(1);
        }
        Ok(QueueOutcome::Completed)
    }

    /// Releases a priority-inheritance mutex held by `holder_slot`, restoring
    /// `base_priority` only when `mutexes_held` reaches `0`.
    ///
    /// # Errors
    /// Returns [`KernelError`] if the handle is invalid/stale or `holder_slot` is not the owner.
    pub fn give_mutex_for_slot(
        &mut self,
        handle: GenHandle,
        holder_slot: usize,
    ) -> Result<(), KernelError> {
        let q_slot = self.resolve_queue(handle)?;
        let current_holder = self
            .queues
            .get(q_slot)
            .ok_or(KernelError::InvalidHandle)?
            .mutex_holder;
        if current_holder != Some(holder_slot) {
            return Err(KernelError::NotMutexOwner);
        }

        let should_restore = if let Some(tcb) = self.tasks.get_mut(holder_slot) {
            tcb.mutexes_held = tcb.mutexes_held.saturating_sub(1);
            if tcb.mutexes_held == 0 && tcb.priority != tcb.base_priority {
                Some(tcb.base_priority)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(base_prio) = should_restore {
            self.set_effective_priority(holder_slot, base_prio);
        }

        let waiter = self
            .queues
            .get_mut(q_slot)
            .and_then(|q| q.wait_recv.pop_front(&mut self.nodes));

        if let Some(w_slot) = waiter {
            if let Some(q) = self.queues.get_mut(q_slot) {
                q.mutex_holder = Some(w_slot);
                q.len = 0;
            }
            if let Some(w_tcb) = self.tasks.get_mut(w_slot) {
                w_tcb.mutexes_held = w_tcb.mutexes_held.saturating_add(1);
                w_tcb.state = TaskState::Ready;
                let w_prio = w_tcb.priority;
                self.link_ready(w_slot, w_prio);
            }
            self.current_task = self.pick_highest_ready_slot();
        } else if let Some(q) = self.queues.get_mut(q_slot) {
            q.mutex_holder = None;
            q.len = 1;
        }
        Ok(())
    }

    /// Returns the `item_size` of a queue, if valid.
    #[must_use]
    pub fn queue_item_size(&self, handle: GenHandle) -> Option<usize> {
        let slot = self.resolve_queue(handle).ok()?;
        self.queues.get(slot).map(|q| q.item_size)
    }

    /// Returns the [`QueueKind`] of a queue, if valid.
    #[must_use]
    pub fn queue_kind(&self, handle: GenHandle) -> Option<QueueKind> {
        let slot = self.resolve_queue(handle).ok()?;
        self.queues.get(slot).map(|q| q.kind)
    }

    /// Returns the slot index of the currently running task, if any.
    #[must_use]
    pub const fn current_task_slot(&self) -> Option<usize> {
        self.current_task
    }

    fn set_effective_priority(&mut self, slot: usize, new_prio: u8) {
        let Some((old_prio, state)) = self.tasks.get(slot).map(|t| (t.priority, t.state)) else {
            return;
        };
        if old_prio == new_prio {
            return;
        }
        if state == TaskState::Ready {
            self.unlink_current_list(slot);
        }
        if let Some(tcb) = self.tasks.get_mut(slot) {
            tcb.priority = new_prio;
        }
        if state == TaskState::Ready {
            self.link_ready(slot, new_prio);
        }
    }

    fn block_current_on_queue_send(
        &mut self,
        slot: usize,
        q_slot: usize,
    ) -> Result<(), KernelError> {
        let q_idx = u8::try_from(q_slot).map_err(|_| KernelError::InvalidHandle)?;
        let prio = self.tasks.get(slot).map_or(0, |t| t.priority);
        let sort_key = TickType::MAX.saturating_sub(u32::from(prio));
        self.unlink_current_list(slot);
        if let Some(tcb) = self.tasks.get_mut(slot) {
            tcb.state = TaskState::Blocked;
        }
        if let Some(q) = self.queues.get_mut(q_slot) {
            q.wait_send
                .insert_sorted(&mut self.nodes, slot, ListId::WaitSend(q_idx), sort_key);
        }
        self.current_task = self.pick_highest_ready_slot();
        Ok(())
    }

    fn block_current_on_queue_recv(
        &mut self,
        slot: usize,
        q_slot: usize,
    ) -> Result<(), KernelError> {
        let q_idx = u8::try_from(q_slot).map_err(|_| KernelError::InvalidHandle)?;
        let prio = self.tasks.get(slot).map_or(0, |t| t.priority);
        let sort_key = TickType::MAX.saturating_sub(u32::from(prio));
        self.unlink_current_list(slot);
        if let Some(tcb) = self.tasks.get_mut(slot) {
            tcb.state = TaskState::Blocked;
        }
        if let Some(q) = self.queues.get_mut(q_slot) {
            q.wait_recv
                .insert_sorted(&mut self.nodes, slot, ListId::WaitReceive(q_idx), sort_key);
        }
        self.current_task = self.pick_highest_ready_slot();
        Ok(())
    }

    fn wake_highest_queue_waiter(&mut self, q_slot: usize, wake_send: bool) -> bool {
        let waiter = if let Some(q) = self.queues.get_mut(q_slot) {
            if wake_send {
                q.wait_send.pop_front(&mut self.nodes)
            } else {
                q.wait_recv.pop_front(&mut self.nodes)
            }
        } else {
            None
        };
        let Some(w_slot) = waiter else {
            return false;
        };
        let w_prio = if let Some(tcb) = self.tasks.get_mut(w_slot) {
            tcb.state = TaskState::Ready;
            tcb.priority
        } else {
            return false;
        };
        self.link_ready(w_slot, w_prio);
        let cur_prio = self
            .current_task
            .and_then(|c| self.tasks.get(c))
            .map_or(0, |t| t.priority);
        w_prio > cur_prio
    }

    fn push_queue_item(&mut self, q_slot: usize, item: &[u8], send_to_front: bool) {
        let Some(q) = self.queues.get_mut(q_slot) else {
            return;
        };
        if q.item_size > 0 {
            let idx = if send_to_front {
                q.head = if q.head == 0 {
                    q.capacity.saturating_sub(1)
                } else {
                    q.head.saturating_sub(1)
                };
                q.head
            } else {
                let pos = q.tail;
                let next = pos.saturating_add(1);
                q.tail = if next >= q.capacity { 0 } else { next };
                pos
            };
            let start = idx.saturating_mul(q.item_size);
            let end = start.saturating_add(q.item_size);
            if let Some(dst) = q.buffer.get_mut(start..end) {
                dst.copy_from_slice(item);
            }
        }
        q.len = q.len.saturating_add(1);
    }

    fn pop_queue_item(&mut self, q_slot: usize, buf: &mut [u8]) {
        let Some(q) = self.queues.get_mut(q_slot) else {
            return;
        };
        if q.item_size > 0 {
            let start = q.head.saturating_mul(q.item_size);
            let end = start.saturating_add(q.item_size);
            if let Some(src) = q.buffer.get(start..end) {
                buf.copy_from_slice(src);
            }
            let next = q.head.saturating_add(1);
            q.head = if next >= q.capacity { 0 } else { next };
        }
        q.len = q.len.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_handle_rejected_after_delete_and_slot_reuse() {
        let mut kernel = KernelState::new();

        // NULL (0) is never valid.
        assert_eq!(GenHandle::from_raw_u32(0), Err(KernelError::InvalidHandle));

        let h1 = kernel
            .create_task(b"t1", 2, 0x1000, 0, 0x2000_0000, 256)
            .expect("create t1");
        assert_ne!(h1.to_raw_u32(), 0);

        kernel.delete_task(Some(h1)).expect("delete t1");

        // Deleting or resolving h1 again must fail loudly with StaleHandle.
        assert_eq!(kernel.resolve_task(h1), Err(KernelError::StaleHandle));
        assert_eq!(kernel.delete_task(Some(h1)), Err(KernelError::StaleHandle));

        // Reusing the same slot bumps generation; old handle h1 must still fail.
        let h2 = kernel
            .create_task(b"t2", 2, 0x1000, 0, 0x2000_0400, 256)
            .expect("create t2");
        assert_eq!(h2.slot(), h1.slot());
        assert_ne!(h2.generation(), h1.generation());
        assert_eq!(kernel.resolve_task(h1), Err(KernelError::StaleHandle));
        assert_eq!(kernel.resolve_task(h2), Ok(h2.slot()));
    }

    #[test]
    fn priority_ordered_ready_lists_and_fifo_round_robin() {
        let mut kernel = KernelState::new();

        let low = kernel
            .create_task(b"low", 1, 0, 0, 0x2000_0000, 128)
            .expect("low");
        let high_a = kernel
            .create_task(b"highA", 5, 0, 0, 0x2000_0200, 128)
            .expect("highA");
        let high_b = kernel
            .create_task(b"highB", 5, 0, 0, 0x2000_0400, 128)
            .expect("highB");

        let first = kernel.start_scheduler().expect("start");
        assert_eq!(first, high_a);

        // Equal priority round-robins FIFO: high_a -> high_b -> high_a.
        assert_eq!(kernel.select_next_task(), Some(high_b));
        assert_eq!(kernel.select_next_task(), Some(high_a));

        // Lower-priority task only runs once both priority-5 tasks are suspended.
        kernel.suspend_task(Some(high_a)).expect("suspend highA");
        kernel.suspend_task(Some(high_b)).expect("suspend highB");
        assert_eq!(kernel.select_next_task(), Some(low));

        // Resuming high_b preempts low on next selection.
        kernel.resume_task(high_b).expect("resume highB");
        assert_eq!(kernel.select_next_task(), Some(high_b));
    }

    #[test]
    fn delayed_and_overflow_delayed_swap_across_tick_wraparound() {
        let mut kernel = KernelState::new();
        kernel.set_tick_count_for_test(TickType::MAX - 2);

        let t_wrap = kernel
            .create_task(b"wrap", 4, 0, 0, 0x2000_0000, 128)
            .expect("wrap");
        let t_pre_wrap = kernel
            .create_task(b"pre", 3, 0, 0, 0x2000_0200, 128)
            .expect("pre");
        let _idle = kernel
            .create_task(b"idle", 0, 0, 0, 0x2000_0400, 128)
            .expect("idle");

        assert_eq!(kernel.start_scheduler().expect("start"), t_wrap);

        // t_wrap delays 5 ticks from u32::MAX - 2 -> wake_tick = 2 (goes to overflow_delayed_list).
        kernel.delay_current(5).expect("delay t_wrap");
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::OverflowDelayed
        );
        assert_eq!(kernel.current_handle(), Some(t_pre_wrap));

        // t_pre_wrap delays 1 tick from u32::MAX - 2 -> wake_tick = u32::MAX - 1 (normal delayed_list).
        kernel.delay_current(1).expect("delay t_pre_wrap");
        assert_eq!(
            kernel.task_info(t_pre_wrap).expect("info").state,
            TaskState::Delayed
        );

        // Tick -> u32::MAX - 1: t_pre_wrap wakes.
        assert!(kernel.advance_tick());
        assert_eq!(
            kernel.task_info(t_pre_wrap).expect("info").state,
            TaskState::Ready
        );
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::OverflowDelayed
        );

        // Tick -> u32::MAX: t_wrap still in overflow.
        kernel.advance_tick();
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::OverflowDelayed
        );

        // Tick -> 0 (wrap-around): lists swap, t_wrap moves to Delayed, not yet wake_tick (2).
        kernel.advance_tick();
        assert_eq!(kernel.tick_count(), 0);
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::Delayed
        );

        // Tick -> 1: still waiting.
        kernel.advance_tick();
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::Delayed
        );

        // Tick -> 2: t_wrap wakes!
        assert!(kernel.advance_tick());
        assert_eq!(
            kernel.task_info(t_wrap).expect("info").state,
            TaskState::Ready
        );
        assert_eq!(kernel.select_next_task(), Some(t_wrap));
    }

    #[test]
    fn priority_inheritance_boosts_low_holder_and_nested_release_restores_at_zero() {
        let mut kernel = KernelState::new();

        let low = kernel
            .create_task(b"low", 1, 0, 0, 0x2000_0000, 128)
            .expect("low");
        let m1 = kernel.create_mutex().expect("m1");
        let m2 = kernel.create_mutex().expect("m2");

        // Low starts and acquires two nested mutexes.
        assert_eq!(kernel.start_scheduler().expect("start"), low);
        assert_eq!(kernel.take_mutex(m1, 10), Ok(QueueOutcome::Completed));
        assert_eq!(kernel.take_mutex(m2, 10), Ok(QueueOutcome::Completed));
        assert_eq!(kernel.task_info(low).expect("low").mutexes_held, 2);

        // Medium (prio 3) and High (prio 6) arrive; High runs and blocks on m1.
        let med = kernel
            .create_task(b"med", 3, 0, 0, 0x2000_0200, 128)
            .expect("med");
        let high = kernel
            .create_task(b"high", 6, 0, 0, 0x2000_0400, 128)
            .expect("high");
        assert_eq!(kernel.select_next_task(), Some(high));

        // High blocks on m1 -> Low is boosted from 1 to 6 and preempts Medium!
        assert_eq!(kernel.take_mutex(m1, 10), Ok(QueueOutcome::Blocked));
        assert_eq!(kernel.task_info(low).expect("low").priority, 6);
        assert_eq!(kernel.task_info(low).expect("low").base_priority, 1);
        assert_eq!(kernel.current_handle(), Some(low));
        assert_ne!(kernel.current_handle(), Some(med));

        // Releasing m2 (mutexes_held: 2 -> 1) MUST NOT drop boosted priority yet.
        let low_slot = low.slot();
        kernel.give_mutex_for_slot(m2, low_slot).expect("give m2");
        assert_eq!(kernel.task_info(low).expect("low").mutexes_held, 1);
        assert_eq!(kernel.task_info(low).expect("low").priority, 6);

        // Releasing m1 (mutexes_held: 1 -> 0) restores Low's base_priority (1) and wakes High.
        kernel.give_mutex_for_slot(m1, low_slot).expect("give m1");
        assert_eq!(kernel.task_info(low).expect("low").mutexes_held, 0);
        assert_eq!(kernel.task_info(low).expect("low").priority, 1);
        assert_eq!(kernel.current_handle(), Some(high));
    }

    #[test]
    fn binary_semaphore_and_queue_with_isr_and_raii_mutex_guard() {
        use crate::queue::{IsrToken, MutexGuard, QueueRef, TaskToken};

        let mut kernel = KernelState::new();
        let low = kernel
            .create_task(b"low", 1, 0, 0, 0x2000_0000, 128)
            .expect("low");
        let high = kernel
            .create_task(b"high", 5, 0, 0, 0x2000_0200, 128)
            .expect("high");

        let sem = kernel.create_binary_semaphore().expect("sem");
        let qh = kernel.create_queue(2, 4).expect("queue");
        let mtx = kernel.create_mutex().expect("mtx");

        let task_tok = TaskToken::new();
        let isr_tok = IsrToken::new();

        assert_eq!(kernel.start_scheduler().expect("start"), high);

        // High blocks on empty binary semaphore; Low runs.
        assert_eq!(
            kernel.queue_receive(sem, &mut [], 10),
            Ok(QueueOutcome::Blocked)
        );
        assert_eq!(kernel.current_handle(), Some(low));

        // ISR gives binary semaphore -> wakes High and reports higher_priority_task_woken = true.
        assert_eq!(kernel.queue_send_from_isr(sem, &[], false), Ok(true));
        assert_eq!(kernel.select_next_task(), Some(high));

        // Queue send/receive + ISR send/receive.
        {
            let mut q = QueueRef::new(&mut kernel, qh);
            assert_eq!(
                q.send(&task_tok, &[1, 2, 3, 4], 0),
                Ok(QueueOutcome::Completed)
            );
            assert_eq!(q.send_from_isr(&isr_tok, &[5, 6, 7, 8]), Ok(false));
            let mut out = [0u8; 4];
            assert_eq!(
                q.receive(&task_tok, &mut out, 0),
                Ok(QueueOutcome::Completed)
            );
            assert_eq!(out, [1, 2, 3, 4]);
            assert_eq!(q.receive_from_isr(&isr_tok, &mut out), Ok(false));
            assert_eq!(out, [5, 6, 7, 8]);
        }

        // RAII MutexGuard acquires and automatically releases on Drop.
        {
            let _guard = MutexGuard::lock(&mut kernel, mtx, &task_tok, 0).expect("lock");
        }
        assert_eq!(kernel.task_info(high).expect("high").mutexes_held, 0);
    }

    #[test]
    fn stack_overflow_guard_catches_out_of_bounds_sp_before_switch() {
        let mut kernel = KernelState::new();
        let t = kernel
            .create_task(b"ovf", 2, 0, 0, 0x2000_1000, 128)
            .expect("create");
        let slot = t.slot();

        // Valid SP near top of 512-byte stack (0x2000_1000..0x2000_1200).
        assert!(kernel.check_stack_bounds(slot, 0x2000_1180));

        // SP encroaching into the bottom 64-byte PendSV frame headroom fails before push.
        assert!(!kernel.check_stack_bounds(slot, 0x2000_1020));
        assert!(!kernel.check_stack_bounds(slot, 0x2000_0FF0));
    }
}
