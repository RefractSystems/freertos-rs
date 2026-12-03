//! Array-indexed intrusive doubly-linked lists for `freertos-rs`.
//!
//! Replaces `FreeRTOS` raw-pointer `List_t` / `ListItem_t` / `pvOwner` structures
//! with `#![forbid(unsafe_code)]` arena indices, eliminating aliasing UB.

#![forbid(unsafe_code)]

/// Maximum number of tasks supported by the static kernel arena.
pub const MAX_TASKS: usize = 64;

/// Maximum number of distinct task priorities (`0..MAX_PRIORITIES`, highest = `31`).
pub const MAX_PRIORITIES: usize = 32;

/// Identifies which list currently owns a [`ListNode`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ListId {
    Ready(u8),
    Delayed,
    OverflowDelayed,
    Suspended,
    WaitSend(u8),
    WaitReceive(u8),
}

/// Intrusive list link stored inside each task slot.
#[derive(Copy, Clone, Debug, Default)]
pub struct ListNode {
    pub prev: Option<usize>,
    pub next: Option<usize>,
    pub list_id: Option<ListId>,
    pub sort_key: u32,
}

impl ListNode {
    /// Creates an unlinked [`ListNode`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            prev: None,
            next: None,
            list_id: None,
            sort_key: 0,
        }
    }
}

/// Intrusive doubly-linked list over a slice of [`ListNode`]s.
#[derive(Copy, Clone, Debug)]
pub struct IndexList {
    head: Option<usize>,
    tail: Option<usize>,
    len: usize,
}

impl Default for IndexList {
    fn default() -> Self {
        Self::new()
    }
}

impl IndexList {
    /// Creates an empty [`IndexList`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            head: None,
            tail: None,
            len: 0,
        }
    }

    /// Returns the number of nodes in the list.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if the list contains no nodes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the index at the front of the list without removing it.
    #[must_use]
    pub const fn peek_front(&self) -> Option<usize> {
        self.head
    }

    /// Appends `idx` to the back of the list (FIFO order).
    pub fn push_back(&mut self, nodes: &mut [ListNode], idx: usize, list_id: ListId) {
        let Some(node) = nodes.get_mut(idx) else {
            return;
        };
        if node.list_id.is_some() {
            return;
        }
        let old_tail = self.tail;
        node.prev = old_tail;
        node.next = None;
        node.list_id = Some(list_id);

        match old_tail.and_then(|t| nodes.get_mut(t)) {
            Some(tail_node) => tail_node.next = Some(idx),
            None => self.head = Some(idx),
        }
        self.tail = Some(idx);
        self.len = self.len.saturating_add(1);
    }

    /// Inserts `idx` in ascending `sort_key` order (FIFO tie-break on equal keys).
    pub fn insert_sorted(
        &mut self,
        nodes: &mut [ListNode],
        idx: usize,
        list_id: ListId,
        sort_key: u32,
    ) {
        let Some(node) = nodes.get(idx) else {
            return;
        };
        if node.list_id.is_some() {
            return;
        }

        let mut insert_before = None;
        let mut cur = self.head;
        while let Some(c) = cur {
            let Some(c_node) = nodes.get(c) else {
                break;
            };
            if sort_key < c_node.sort_key {
                insert_before = Some(c);
                break;
            }
            cur = c_node.next;
        }

        if let Some(c) = insert_before {
            let prev = nodes.get(c).and_then(|n| n.prev);
            if let Some(node) = nodes.get_mut(idx) {
                node.sort_key = sort_key;
                node.list_id = Some(list_id);
                node.prev = prev;
                node.next = Some(c);
            }
            if let Some(c_node) = nodes.get_mut(c) {
                c_node.prev = Some(idx);
            }
            match prev.and_then(|p| nodes.get_mut(p)) {
                Some(p_node) => p_node.next = Some(idx),
                None => self.head = Some(idx),
            }
            self.len = self.len.saturating_add(1);
            return;
        }

        if let Some(node) = nodes.get_mut(idx) {
            node.sort_key = sort_key;
        }
        self.push_back(nodes, idx, list_id);
    }

    /// Removes `idx` from this list in O(1).
    pub fn remove(&mut self, nodes: &mut [ListNode], idx: usize, expected_list: ListId) {
        let Some(node) = nodes.get(idx) else {
            return;
        };
        if node.list_id != Some(expected_list) {
            return;
        }
        let prev = node.prev;
        let next = node.next;

        match prev.and_then(|p| nodes.get_mut(p)) {
            Some(p_node) => p_node.next = next,
            None => self.head = next,
        }
        match next.and_then(|n| nodes.get_mut(n)) {
            Some(n_node) => n_node.prev = prev,
            None => self.tail = prev,
        }

        if let Some(node) = nodes.get_mut(idx) {
            node.prev = None;
            node.next = None;
            node.list_id = None;
        }
        self.len = self.len.saturating_sub(1);
    }

    /// Pops and returns the front node index, if non-empty.
    pub fn pop_front(&mut self, nodes: &mut [ListNode]) -> Option<usize> {
        let head = self.head?;
        let next = nodes.get(head).and_then(|n| n.next);
        self.head = next;
        match next.and_then(|n| nodes.get_mut(n)) {
            Some(n_node) => n_node.prev = None,
            None => self.tail = None,
        }
        if let Some(head_node) = nodes.get_mut(head) {
            head_node.prev = None;
            head_node.next = None;
            head_node.list_id = None;
        }
        self.len = self.len.saturating_sub(1);
        Some(head)
    }

    /// Rotates the front node to the back of the list and returns the new front.
    pub fn rotate_front_to_back(
        &mut self,
        nodes: &mut [ListNode],
        list_id: ListId,
    ) -> Option<usize> {
        if self.len <= 1 {
            return self.head;
        }
        let front = self.pop_front(nodes)?;
        self.push_back(nodes, front, list_id);
        self.head
    }
}
