/// Where a value stands in a record, which decides how a number that is not finite is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    /// The whole record, or a member dropped for a repeated name: a number that is not finite is refused.
    Alone,
    /// A value inside another one: a number that is not finite is written as `null`.
    Within,
}
