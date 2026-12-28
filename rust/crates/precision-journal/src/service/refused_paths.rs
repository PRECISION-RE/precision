use precision_project_format::constants::PATH_SEPARATOR;
use std::collections::BTreeSet;

/// Exact rejected file or rejected ancestor directory, with component boundaries preserved.
pub(super) fn is_refused(paths: &BTreeSet<&str>, mut relative: &str) -> bool {
    loop {
        if paths.contains(relative) {
            return true;
        }
        let Some((parent, _)) = relative.rsplit_once(PATH_SEPARATOR) else {
            return false;
        };
        relative = parent;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refused_directories_cover_descendants_without_matching_similar_prefixes() {
        let paths = BTreeSet::from(["precision/conflicts", "precision/types/known.jsonl"]);
        assert!(is_refused(&paths, "precision/conflicts/id.jsonl"));
        assert!(is_refused(&paths, "precision/conflicts"));
        assert!(is_refused(&paths, "precision/types/known.jsonl"));
        assert!(!is_refused(&paths, "precision/conflicts-other/id.jsonl"));
        assert!(!is_refused(&paths, "precision/types/other.jsonl"));
    }
}
