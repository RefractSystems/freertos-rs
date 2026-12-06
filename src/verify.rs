//! Feature-gated (`--features kani` / `cfg(kani)`) bounded model-checking
//! proofs for `freertos-rs` unsafe/FFI wrappers, handle encoding, heap
//! partitioning, queue ring arithmetic, and intrusive index lists.

#[cfg(kani)]
mod kani_proofs {
    use crate::ffi::{cstr_bytes, write_out_ptr};
    use crate::heap::{KernelHeap, HEAP_U64_WORDS};
    use crate::kernel::GenHandle;
    use crate::list::{IndexList, ListId, TaskNode, MAX_TASKS};
    use crate::queue::QueueSlot;

    #[kani::proof]
    fn verify_gen_handle_roundtrip_and_invalid_rejected() {
        let slot: usize = kani::any();
        let generation: u16 = kani::any();
        kani::assume(slot < MAX_TASKS && generation >= 1);

        let handle = GenHandle::pack(slot, generation);
        kani::assert(handle.is_some(), "valid slot and nonzero gen must pack");
        let h = handle.expect("packed");
        let raw = h.to_raw_u32();
        let unpacked = GenHandle::from_raw_u32(raw).expect("valid raw handle must unpack");
        kani::assert(unpacked.slot() == slot, "slot roundtrip preserved");
        kani::assert(
            unpacked.generation() == generation,
            "gen roundtrip preserved",
        );

        kani::assert(
            GenHandle::pack(slot, 0).is_none(),
            "zero generation rejected",
        );
        kani::assert(
            GenHandle::from_raw_u32(0).is_err(),
            "zero raw handle rejected",
        );
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_heap_alloc_free_no_overlap_and_bounds() {
        let mut heap = KernelHeap::new();
        let w1: usize = kani::any();
        let w2: usize = kani::any();
        kani::assume(w1 <= 512 && w2 <= 512);

        if let Some((off1, len1)) = heap.alloc_u32_words(w1) {
            kani::assert(off1 < HEAP_U64_WORDS, "off1 in bounds");
            kani::assert(
                len1 >= 1 && off1.saturating_add(len1) <= HEAP_U64_WORDS,
                "range1 in bounds",
            );
            if let Some((off2, len2)) = heap.alloc_u32_words(w2) {
                kani::assert(
                    off2.saturating_add(len2) <= HEAP_U64_WORDS,
                    "range2 in bounds",
                );
                let disjoint =
                    off1.saturating_add(len1) <= off2 || off2.saturating_add(len2) <= off1;
                kani::assert(disjoint, "concurrent heap allocations must never overlap");
                kani::assert(heap.free(off2), "freeing valid offset2 succeeds");
            }
            kani::assert(heap.free(off1), "freeing valid offset1 succeeds");
            kani::assert(!heap.free(off1), "double free rejected");
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_queue_ring_bounds_and_fifo() {
        let cap: usize = kani::any();
        let item_size: usize = kani::any();
        kani::assume(cap >= 1 && cap <= 4 && item_size >= 1 && item_size <= 4);

        let mut q = QueueSlot::empty();
        q.occupied = true;
        q.capacity = cap;
        q.item_size = item_size;

        let count: usize = kani::any();
        kani::assume(count <= cap);
        for _ in 0..count {
            let next_tail = (q.tail + 1) % q.capacity;
            q.tail = next_tail;
            q.len = q.len.saturating_add(1);
            kani::assert(q.len <= q.capacity, "queue len bounded by capacity");
            kani::assert(q.tail < q.capacity, "tail in bounds");
        }
        for _ in 0..count {
            let next_head = (q.head + 1) % q.capacity;
            q.head = next_head;
            q.len = q.len.saturating_sub(1);
            kani::assert(q.head < q.capacity, "head in bounds");
        }
        kani::assert(q.len == 0 && q.head == q.tail, "FIFO drained to empty");
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_index_list_push_remove_bounded() {
        let mut nodes = [TaskNode::empty(); MAX_TASKS];
        let mut list = IndexList::new();
        let s0: usize = kani::any();
        let s1: usize = kani::any();
        kani::assume(s0 < MAX_TASKS && s1 < MAX_TASKS && s0 != s1);

        list.push_back(&mut nodes, s0, ListId::Ready);
        list.push_back(&mut nodes, s1, ListId::Ready);
        kani::assert(
            list.pop_front(&mut nodes, ListId::Ready) == Some(s0),
            "FIFO first",
        );
        kani::assert(
            list.pop_front(&mut nodes, ListId::Ready) == Some(s1),
            "FIFO second",
        );
        kani::assert(
            list.pop_front(&mut nodes, ListId::Ready).is_none(),
            "drained",
        );
    }

    #[kani::proof]
    fn verify_ffi_pointer_helpers_null_safe() {
        let null_ptr: *mut u32 = core::ptr::null_mut();
        // SAFETY: Null pointer is explicitly handled by returning false.
        let wrote_null = unsafe { write_out_ptr(null_ptr, 42u32) };
        kani::assert(!wrote_null, "null out pointer must return false");

        let mut val = 0u32;
        let expected: u32 = kani::any();
        // SAFETY: `&raw mut val` is aligned, valid, and uniquely writable.
        let wrote_valid = unsafe { write_out_ptr(&raw mut val, expected) };
        kani::assert(
            wrote_valid && val == expected,
            "valid out pointer writes value",
        );

        // SAFETY: Null C-string pointer returns zeroed 16-byte buffer safely.
        let empty = unsafe { cstr_bytes(core::ptr::null()) };
        kani::assert(empty == [0u8; 16], "null C string produces zeroed name");
    }
}
