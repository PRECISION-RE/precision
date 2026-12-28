use std::collections::BTreeMap;
use std::path::Path;

use protox::Error;
use protox::file::{File, FileResolver};

/// Protobuf sources held in memory, found by their file name before any directory is searched.
#[derive(Debug, Clone, Default)]
pub(super) struct VirtualFiles {
    sources: BTreeMap<String, String>,
}

impl VirtualFiles {
    pub(super) fn insert(&mut self, name: &str, source: &str) {
        self.sources.insert(name.to_owned(), source.to_owned());
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.sources.contains_key(name)
    }
}

impl FileResolver for VirtualFiles {
    fn resolve_path(&self, path: &Path) -> Option<String> {
        let name = path.to_str()?;
        self.contains(name).then(|| name.to_owned())
    }

    fn open_file(&self, name: &str) -> Result<File, Error> {
        match self.sources.get(name) {
            Some(source) => File::from_source(name, source),
            None => Err(Error::file_not_found(name)),
        }
    }
}
