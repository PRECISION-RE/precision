//! Diagnostic of the native stack at the entry of the stored-bytes codec.
//!
//! The codec validates a stored source on the stack of whoever opens the catalogue, so the stack left to it is the
//! stack of its caller chain. A probe records the lowest address the codec was entered at on the calling thread; a
//! test that knows the address it started the chain at reads the depth of the chain at the codec entry. It is a
//! measurement, not a limit: nothing in the product reads it.

use std::cell::Cell;

thread_local! {
    /// Lowest stack address the codec was entered at on this thread; `usize::MAX` before any entry.
    static LOWEST_ENTRY: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// Address of a local of the calling frame: the stack grows towards lower addresses on the supported targets.
#[inline(never)]
#[must_use]
pub fn address() -> usize {
    let marker = 0_u8;
    std::ptr::addr_of!(marker) as usize
}

/// Forgets the entries observed on this thread.
pub fn reset() {
    LOWEST_ENTRY.with(|lowest| lowest.set(usize::MAX));
}

/// The lowest address the codec was entered at on this thread since the last reset, `None` when it was not entered.
#[must_use]
pub fn lowest_entry() -> Option<usize> {
    let lowest = LOWEST_ENTRY.with(Cell::get);
    (lowest != usize::MAX).then_some(lowest)
}

/// Records an entry of the codec at the calling frame.
pub(crate) fn observe_entry() {
    let here = address();
    LOWEST_ENTRY.with(|lowest| lowest.set(lowest.get().min(here)));
}
