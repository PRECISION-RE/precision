//! Pass memory ceilings derived from the operation they bound, under the product's own admission.

use precision_resource_bounds::ResourceBounds;

/// Least pass memory, of one byte or more, under which `completes` holds.
///
/// `completes` runs one operation under the bounds it is given and reports whether it finished.
/// It holds under every ceiling from the least one up, so the least one is found by bisection.
///
/// # Panics
///
/// When the operation does not complete under the default ceiling.
pub(super) fn least_pass_memory(mut completes: impl FnMut(&ResourceBounds) -> bool) -> u64 {
    let mut under = |bytes| completes(&ResourceBounds::builder().pass_memory_bytes(bytes).build());
    let default =
        ResourceBounds::default().limit(precision_resource_bounds::ResourceBound::PassMemory);
    assert!(
        under(default),
        "the operation completes under the default pass memory"
    );
    let mut refused = 0;
    let mut admitted = default;
    while admitted - refused > 1 {
        let middle = refused + (admitted - refused) / 2;
        if under(middle) {
            admitted = middle;
        } else {
            refused = middle;
        }
    }
    admitted
}
