use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use super::store_write::StoreWrite;

pub(super) type WriteLog = Arc<Mutex<Vec<StoreWrite>>>;

/// Opening a project names its store by path. Keep a weak handle while it is open so that
/// the test can watch a fresh instance without owning the project or sharing observations.
static OPEN: Mutex<BTreeMap<PathBuf, Weak<Mutex<Vec<StoreWrite>>>>> = Mutex::new(BTreeMap::new());

pub(super) fn opened(path: &Path) -> WriteLog {
    let mut stores = OPEN.lock().unwrap();
    stores.retain(|_, log| log.strong_count() > 0);
    let path = path.canonicalize().unwrap();
    if let Some(log) = stores.get(&path).and_then(Weak::upgrade) {
        return log;
    }
    let log = Arc::default();
    stores.insert(path, Arc::downgrade(&log));
    log
}

pub(super) fn take_writes(path: &Path) -> Vec<StoreWrite> {
    let path = path.canonicalize().unwrap();
    let log = OPEN
        .lock()
        .unwrap()
        .get(&path)
        .and_then(Weak::upgrade)
        .expect("the project has an open recording store");
    std::mem::take(&mut *log.lock().unwrap())
}

pub(super) fn record(log: &WriteLog, write: StoreWrite) {
    log.lock().unwrap().push(write);
}
