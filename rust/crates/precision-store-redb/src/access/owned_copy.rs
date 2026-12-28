#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static COPIED_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// Owned store-result payload copy.
pub(super) fn copy_bytes(bytes: &[u8]) -> Vec<u8> {
    #[cfg(test)]
    COPIED_BYTES.with(|copied| copied.set(copied.get().saturating_add(bytes.len())));
    bytes.to_vec()
}

#[cfg(test)]
pub(super) fn reset_copied_bytes() {
    COPIED_BYTES.set(0);
}

#[cfg(test)]
pub(super) fn copied_bytes() -> usize {
    COPIED_BYTES.get()
}
