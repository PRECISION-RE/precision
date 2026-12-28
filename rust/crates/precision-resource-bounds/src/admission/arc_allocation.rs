use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;

// The pinned Arc layout contains strong and weak reference counters.
const ARC_REFERENCE_COUNTERS: usize = 2;

/// Requested shared-owner layout on the pinned Rust toolchain.
#[must_use]
pub fn requested_bytes<T>() -> Option<usize> {
    Layout::new::<[AtomicUsize; ARC_REFERENCE_COUNTERS]>()
        .extend(Layout::new::<T>())
        .ok()
        .map(|(layout, _)| layout.pad_to_align().size())
}

#[cfg(test)]
mod tests {
    use super::{ARC_REFERENCE_COUNTERS, requested_bytes};

    #[test]
    fn requested_layout_includes_the_value_and_reference_counters() {
        let bytes = requested_bytes::<u64>().expect("representable layout");
        assert!(
            bytes
                >= size_of::<u64>()
                    + ARC_REFERENCE_COUNTERS * size_of::<std::sync::atomic::AtomicUsize>()
        );
        assert_eq!(bytes % align_of::<u64>(), 0);
    }
}
