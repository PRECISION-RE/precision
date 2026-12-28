use crate::FactKey;

/// Strict dependency order with duplicate slots removed in place.
pub(super) fn normalize_dependencies(dependencies: &mut Vec<FactKey>) {
    dependencies.sort_unstable();
    dependencies.dedup();
}
