use super::error::RejectionReason;

/// A file of the tree that was not imported, with the reason; the other files import regardless.
#[derive(Debug)]
pub struct RejectedFile {
    path: String,
    reason: RejectionReason,
}

impl RejectedFile {
    /// File at the project-relative `path` refused for `reason`.
    #[must_use]
    pub const fn new(path: String, reason: RejectionReason) -> Self {
        Self { path, reason }
    }

    /// Project-relative path of the file, components joined by `/`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Why the file was not imported.
    #[must_use]
    pub const fn reason(&self) -> &RejectionReason {
        &self.reason
    }

    /// Transfers the path and complete refusal cause to a retaining consumer.
    #[must_use]
    pub fn into_parts(self) -> (String, RejectionReason) {
        (self.path, self.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership_transfer_retains_the_path_and_original_cause() {
        let file = RejectedFile::new("precision/invalid".into(), RejectionReason::NotARegularFile);
        let (path, reason) = file.into_parts();
        assert_eq!(path, "precision/invalid");
        assert!(matches!(reason, RejectionReason::NotARegularFile));
    }
}
