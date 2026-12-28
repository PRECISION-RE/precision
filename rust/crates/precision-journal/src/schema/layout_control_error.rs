/// Typed refusal of a stored layout control: each cause keeps the stored bytes unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LayoutControlError {
    /// The control names a representation tag this build does not read: a newer or undelivered encoding.
    #[error(
        "the stored layout control names representation tag {tag}, which this build does not read"
    )]
    UnknownTag {
        /// The tag byte found.
        tag: u8,
    },
    /// The control has the right tag but a state byte or length that does not validate: integrity failure.
    #[error("the stored layout control of representation {tag} fails its integrity check")]
    Integrity {
        /// The tag byte found.
        tag: u8,
    },
    /// The control is empty: the store carries the control key with no value.
    #[error("the stored layout control is empty")]
    Empty,
}
