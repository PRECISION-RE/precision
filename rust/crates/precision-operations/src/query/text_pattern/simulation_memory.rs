//! Heap of one capture-free search with the cursor's Thompson interpreter.

use regex_automata::nfa::thompson::State;
use regex_automata::util::primitives::{NonMaxUsize, SmallIndex, StateID};
use regex_cursor::engines::pikevm::PikeVM;

/// The current and next sets each hold a dense and a sparse state index.
const ACTIVE_SETS: usize = 2;
const INDEXES_PER_SET: usize = 2;
/// Even without captures the interpreter reserves a start and an end per pattern.
const OFFSETS_PER_PATTERN: usize = 2;
/// The initial capacity of a growing vector of these non-byte elements.
const INITIAL_CAPACITY: usize = 4;
/// When a full work stack grows its capacity can double.
const CAPACITY_GROWTH: usize = 2;
/// One pending alternative fits in the tag, slot index and optional offset of a capture restore.
const FRAME_BYTES: usize = size_of::<(StateID, SmallIndex, Option<NonMaxUsize>)>();

/// Bound the two active sets and the work stack before constructing the cache.
///
/// The cursor marks a state visited before following its empty transitions.
/// Each union can therefore put all but its first alternative on the stack
/// at most once per closure. A search without captures pushes no restores.
pub(super) fn workspace(machine: &PikeVM) -> usize {
    let nfa = machine.get_nfa();
    let states = nfa.states();
    let index = states
        .len()
        .max(INITIAL_CAPACITY)
        .saturating_mul(size_of::<StateID>());
    let slots = nfa
        .pattern_len()
        .saturating_mul(OFFSETS_PER_PATTERN)
        .max(INITIAL_CAPACITY)
        .saturating_mul(size_of::<Option<NonMaxUsize>>());
    let sets = index
        .saturating_mul(INDEXES_PER_SET)
        .saturating_add(slots)
        .saturating_mul(ACTIVE_SETS);
    // Each closure begins by pushing its starting state.
    let pending = states.iter().fold(1_usize, |pending, state| {
        let added = match state {
            State::BinaryUnion { .. } => 1,
            State::Union { alternates } => alternates.len().saturating_sub(1),
            _ => 0,
        };
        pending.saturating_add(added)
    });
    let stack = pending
        .saturating_mul(CAPACITY_GROWTH)
        .max(INITIAL_CAPACITY)
        .saturating_mul(FRAME_BYTES);
    sets.saturating_add(stack)
}
