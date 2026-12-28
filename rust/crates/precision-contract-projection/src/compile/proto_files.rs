use std::fs;
use std::path::Path;

use super::constants::PROTO_EXTENSION;
use super::error::CompileError;

/// The protobuf files under `directory`, named relative to `root` with forward slashes, sorted.
///
/// These are the entry files a build hands to [`SourceSet::compile`](super::SourceSet::compile) so that every file of
/// the contract is compiled, whether or not another file imports it.
///
/// # Errors
///
/// [`CompileError::ListSources`] when a directory under `directory` cannot be read.
pub fn proto_files(root: &Path, directory: &Path) -> Result<Vec<String>, CompileError> {
    let mut found = Vec::new();
    collect(root, directory, &mut found)?;
    found.sort();
    Ok(found)
}

fn collect(root: &Path, directory: &Path, found: &mut Vec<String>) -> Result<(), CompileError> {
    let list_error = |source| CompileError::ListSources {
        path: directory.to_path_buf(),
        source,
    };
    for entry in fs::read_dir(directory).map_err(list_error)? {
        let path = entry.map_err(list_error)?.path();
        if path.is_dir() {
            collect(root, &path, found)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == PROTO_EXTENSION)
            && let Ok(relative) = path.strip_prefix(root)
        {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}
