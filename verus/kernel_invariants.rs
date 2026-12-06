//! Selective Verus deductive invariant proofs for `freertos-rs` (unbounded
//! handle encoding, heap conservation/non-overlap, and ring-buffer invariants).
//!
//! Run with: `verus verus/kernel_invariants.rs`

#[allow(unused_imports)]
use vstd::prelude::*;

verus! {

pub open spec fn valid_handle(slot: nat, generation: nat, max_tasks: nat) -> bool {
    slot < max_tasks && generation >= 1 && generation <= 0xFFFF
}

pub open spec fn pack_handle(slot: nat, generation: nat) -> nat {
    (generation * 65536nat) + slot
}

pub open spec fn unpack_slot(raw: nat) -> nat {
    raw % 65536nat
}

pub open spec fn unpack_gen(raw: nat) -> nat {
    raw / 65536nat
}

pub proof fn lemma_handle_roundtrip(slot: nat, generation: nat, max_tasks: nat)
    requires
        valid_handle(slot, generation, max_tasks),
        max_tasks <= 65536nat,
    ensures
        unpack_slot(pack_handle(slot, generation)) == slot,
        unpack_gen(pack_handle(slot, generation)) == generation,
        pack_handle(slot, generation) >= 65536nat,
{
    let raw = pack_handle(slot, generation);
    assert(raw == generation * 65536nat + slot);
    assert(slot < 65536nat);
    assert(raw % 65536nat == slot) by (nonlinear_arith)
        requires raw == generation * 65536nat + slot, slot < 65536nat;
    assert(raw / 65536nat == generation) by (nonlinear_arith)
        requires raw == generation * 65536nat + slot, slot < 65536nat;
}

pub open spec fn valid_ring(head: nat, tail: nat, len: nat, cap: nat) -> bool {
    cap >= 1 && len <= cap && head < cap && tail < cap
        && tail == ((head + len) % cap)
}

pub proof fn lemma_ring_push_preserves_invariant(head: nat, tail: nat, len: nat, cap: nat)
    requires
        valid_ring(head, tail, len, cap),
        len < cap,
    ensures
        valid_ring(head, ((tail + 1) % cap), len + 1, cap),
{
    let next_tail = (tail + 1) % cap;
    assert((head + len + 1) % cap == (((head + len) % cap) + 1) % cap) by (nonlinear_arith)
        requires cap >= 1;
}

pub proof fn lemma_ring_pop_preserves_invariant(head: nat, tail: nat, len: nat, cap: nat)
    requires
        valid_ring(head, tail, len, cap),
        len >= 1,
    ensures
        valid_ring(((head + 1) % cap), tail, (len - 1) as nat, cap),
{
    let next_head = (head + 1) % cap;
    assert(((next_head + (len - 1)) % cap) == ((head + len) % cap)) by (nonlinear_arith)
        requires cap >= 1, len >= 1, next_head == (head + 1) % cap;
}

pub proof fn lemma_heap_split_conserves_words(
    block_offset: nat,
    block_len: nat,
    alloc_len: nat,
    total_words: nat,
)
    requires
        block_offset + block_len <= total_words,
        alloc_len >= 1,
        alloc_len <= block_len,
    ensures
        block_offset + alloc_len <= total_words,
        (block_offset + alloc_len) + (block_len - alloc_len) == block_offset + block_len,
{
}

} // verus!
