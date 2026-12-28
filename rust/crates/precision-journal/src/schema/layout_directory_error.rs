/// Typed refusal of a stored layout selector or family descriptor: each cause keeps the stored bytes unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LayoutDirectoryError {
    /// The record names a version this build does not read: a newer or undelivered encoding.
    #[error("the stored layout record names version {version}, which this build does not read")]
    UnknownVersion {
        /// The version byte found.
        version: u8,
    },
    /// The record has the right version but a length, state or generation that does not validate.
    #[error("the stored layout record of version {version} fails its integrity check")]
    Integrity {
        /// The version byte found.
        version: u8,
    },
    /// The record is empty: the store carries its key with no value.
    #[error("the stored layout record is empty")]
    Empty,
}
