/// Retained scalar support in semantic order.
pub(super) enum ScopedScalarValue<S> {
    Absent,
    Resolved(S),
    Unresolved(Vec<S>),
}
