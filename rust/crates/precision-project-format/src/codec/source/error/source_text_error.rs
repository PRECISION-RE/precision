use std::convert::Infallible;
use std::error::Error;

use precision_resource_bounds::ResourceBoundError;

use crate::codec::{SourceError, SourceKind};

/// Failure to validate one borrowed JSON string value.
#[derive(Debug, thiserror::Error)]
pub enum SourceTextError<Admission: Error + 'static = ResourceBoundError> {
    /// Complete grammatical source with a non-string root.
    #[error("expected a JSON string at byte {offset}, found {found:?}")]
    NotString {
        /// Exact root token start.
        offset: usize,
        /// Actual root category without token ownership.
        found: SourceKind,
    },
    /// Original source traversal failure, preserving its distinct category.
    #[error("JSON string traversal failed")]
    Traversal {
        /// Original lexical, grammar or resource cause.
        #[source]
        source: SourceError<Admission, Infallible>,
    },
}
