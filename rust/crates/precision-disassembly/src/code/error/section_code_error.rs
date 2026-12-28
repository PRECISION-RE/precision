use thiserror::Error;

/// Why the code of a section cannot be taken.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SectionCodeError {
    /// The image has no section of that name.
    #[error("the image has no section named {name}")]
    NoSuchSection {
        /// The name asked for.
        name: String,
    },
}
