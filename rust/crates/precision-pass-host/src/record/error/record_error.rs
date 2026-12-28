use std::error::Error;
use std::sync::Arc;

use precision_error_cause::Cause;
use thiserror::Error;

/// Failure of an in-flight record to keep or clear an identity.
///
/// The failure of the record that raised it is kept as the source, shared so that the error stays cloneable.
#[derive(Debug, Clone, Error)]
pub enum RecordError {
    /// The record could not store the identity of the pass that is about to run.
    #[error("the in-flight record could not be written")]
    WriteFailed {
        /// What the record reports.
        #[source]
        source: Cause<Arc<dyn Error + Send + Sync>>,
    },
    /// The record could not clear the identity of the pass that ended.
    #[error("the in-flight record could not be cleared")]
    ClearFailed {
        /// What the record reports.
        #[source]
        source: Cause<Arc<dyn Error + Send + Sync>>,
    },
}

impl RecordError {
    /// The error of a record that could not store an identity because of `source`.
    pub fn write_failed(source: impl Error + Send + Sync + 'static) -> Self {
        Self::write_failed_shared(Arc::new(source))
    }

    /// The error of a record that could not clear an identity because of `source`.
    pub fn clear_failed(source: impl Error + Send + Sync + 'static) -> Self {
        Self::clear_failed_shared(Arc::new(source))
    }

    /// Retains an existing shared write cause without another allocation.
    #[must_use]
    pub fn write_failed_shared(source: Arc<dyn Error + Send + Sync>) -> Self {
        Self::WriteFailed {
            source: source.into(),
        }
    }

    /// Retains an existing shared clear cause without another allocation.
    #[must_use]
    pub fn clear_failed_shared(source: Arc<dyn Error + Send + Sync>) -> Self {
        Self::ClearFailed {
            source: source.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_shared_causes_retain_native_identity_without_nesting() {
        let pointer: Arc<dyn Error + Send + Sync> =
            Arc::new(std::io::Error::other("record failure"));
        let alias = Arc::clone(&pointer);
        let failure = RecordError::write_failed_shared(pointer);
        let retained = failure.clone();
        assert_eq!(Arc::strong_count(&alias), 3);
        for error in [&failure, &retained] {
            assert!(error.source().unwrap().is::<std::io::Error>());
            assert!(!error.source().unwrap().is::<Arc<dyn Error + Send + Sync>>());
            assert!(std::ptr::eq(
                error
                    .source()
                    .unwrap()
                    .downcast_ref::<std::io::Error>()
                    .unwrap(),
                alias.downcast_ref::<std::io::Error>().unwrap(),
            ));
        }
        let RecordError::WriteFailed { source } = retained else {
            panic!("expected a write cause");
        };
        assert!(Arc::ptr_eq(&alias, &source.into_inner()));
        let cleared = RecordError::clear_failed_shared(Arc::clone(&alias));
        assert!(std::ptr::eq(
            cleared
                .source()
                .unwrap()
                .downcast_ref::<std::io::Error>()
                .unwrap(),
            alias.downcast_ref::<std::io::Error>().unwrap(),
        ));
        let RecordError::ClearFailed { source } = cleared else {
            panic!("expected a clear cause");
        };
        assert!(Arc::ptr_eq(&alias, &source.into_inner()));
    }

    #[test]
    fn concrete_causes_keep_the_actual_io_error() {
        for failure in [
            RecordError::write_failed(std::io::Error::other("write")),
            RecordError::clear_failed(std::io::Error::other("clear")),
        ] {
            assert!(failure.source().unwrap().is::<std::io::Error>());
        }
    }
}
