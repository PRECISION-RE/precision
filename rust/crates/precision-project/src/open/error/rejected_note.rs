use std::sync::Arc;

use precision_error_cause::Cause;
use precision_project_format::{RejectedFile, RejectionReason};
use thiserror::Error;

/// A refused project file with its complete retained cause.
#[derive(Debug, Clone, Error)]
#[error("{reason}")]
pub struct RejectedNote {
    path: String,
    #[source]
    reason: Cause<Arc<RejectionReason>>,
}

impl From<RejectedFile> for RejectedNote {
    fn from(file: RejectedFile) -> Self {
        let (path, reason) = file.into_parts();
        Self {
            path,
            reason: Arc::new(reason).into(),
        }
    }
}

impl RejectedNote {
    /// Project-relative path of the file, components joined by `/`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Complete typed cause of the file refusal.
    #[must_use]
    pub fn reason(&self) -> &RejectionReason {
        &self.reason
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn cloned_notes_retain_the_same_typed_cause_and_display() {
        let note = RejectedNote::from(RejectedFile::new(
            "precision/invalid".into(),
            RejectionReason::NotARegularFile,
        ));
        let retained = note.clone();
        assert_eq!(retained.path(), "precision/invalid");
        assert!(std::ptr::eq(note.reason(), retained.reason()));
        assert!(matches!(
            retained.reason(),
            RejectionReason::NotARegularFile
        ));
        assert!(retained.source().unwrap().is::<RejectionReason>());
        assert!(!retained.source().unwrap().is::<Arc<RejectionReason>>());
        assert_eq!(retained.to_string(), retained.reason().to_string());
    }
}
