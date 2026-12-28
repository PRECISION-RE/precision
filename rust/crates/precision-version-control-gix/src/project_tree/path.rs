use crate::constants::{BANNED_PATH_CHARACTERS, PROJECT_DIRECTORY};

/// Repository-relative project path with canonical lexical components.
pub(crate) fn is_project_path(path: &str) -> bool {
    path.strip_prefix(PROJECT_DIRECTORY)
        .is_some_and(|suffix| suffix.starts_with('/'))
        && path.split('/').all(is_project_component)
}

/// One exact tree-entry name, without separators or lexical aliases.
pub(crate) fn is_project_component(component: &str) -> bool {
    !component.is_empty()
        && component != "."
        && component != ".."
        && !component.contains('/')
        && !component.contains(BANNED_PATH_CHARACTERS)
}

#[cfg(test)]
mod tests {
    use super::is_project_path;

    #[test]
    fn project_paths_require_the_exact_prefix_and_canonical_components() {
        for path in [
            "precision/project.json",
            "precision/entities/é.json",
            "precision/a:b",
        ] {
            assert!(is_project_path(path), "{path}");
        }
        for path in [
            "precision",
            "precision/",
            "precision-other/file",
            "/precision/file",
            "precision//file",
            "precision/./file",
            "precision/../file",
            "precision/a/../../file",
            "precision/a\\file",
            "precision/a\0file",
        ] {
            assert!(!is_project_path(path), "{path:?}");
        }
    }
}
