/// Which files of the project tree differ from the last checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TreeStatus {
    changed: Vec<String>,
}

impl TreeStatus {
    /// Status listing `changed`, project-relative paths joined by `/`; they are sorted and freed of duplicates.
    #[must_use]
    pub fn new(mut changed: Vec<String>) -> Self {
        changed.sort_unstable();
        changed.dedup();
        Self { changed }
    }

    /// The files that were added, modified or deleted since the last checkpoint, sorted.
    #[must_use]
    pub fn changed(&self) -> &[String] {
        &self.changed
    }

    /// Whether the tree is exactly the last checkpoint.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.changed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::TreeStatus;

    #[test]
    fn paths_are_sorted_and_freed_of_duplicates() {
        let status = TreeStatus::new(vec!["b".to_owned(), "a".to_owned(), "b".to_owned()]);
        assert_eq!(status.changed(), ["a", "b"]);
        assert!(!status.is_clean());
        assert!(TreeStatus::default().is_clean());
    }
}
