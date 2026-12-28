/// What a catalogue write is for, which decides how the byte and count limits judge it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteKind {
    /// A transition the canonical state requires, or one that only moves the state slot of an existing header.
    /// The limits never refuse it: the reserve is set aside for it.
    Mandatory,
    /// A publication of output, or a new header: judged by [`admit_growth`](crate::derived::usage::admit_growth).
    Optional,
}
