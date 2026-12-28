use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;

pub(crate) fn shared_allocation_size<Value>() -> Option<u64> {
    let (layout, _) = Layout::new::<AtomicUsize>()
        .extend(Layout::new::<Value>())
        .ok()?;
    u64::try_from(layout.pad_to_align().size()).ok()
}
