//! Test-only observation of item rows materialized into catalogue results.

use std::cell::RefCell;

thread_local! {
    static MATERIALIZED_KEYS: RefCell<Option<Vec<Vec<u8>>>> = const { RefCell::new(None) };
    static CATALOGUE_PARTS: RefCell<Option<Vec<LoadedParts>>> = const { RefCell::new(None) };
}

/// Namespace with its loaded claim, read and qualification parts.
type LoadedParts = (precision_claims::NamespaceId, bool, bool, bool);

struct CaptureGuard;

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        MATERIALIZED_KEYS.with(|keys| drop(keys.borrow_mut().take()));
        CATALOGUE_PARTS.with(|parts| drop(parts.borrow_mut().take()));
    }
}

/// Captures complete physical item keys materialized on the calling thread.
///
/// Each catalogue tuple names a namespace and the loaded claim, read and qualification parts.
///
/// # Panics
/// A capture is already active on this thread: one operation owns the observation.
pub fn capture<T>(operation: impl FnOnce() -> T) -> (T, Vec<Vec<u8>>, Vec<LoadedParts>) {
    MATERIALIZED_KEYS.with(|keys| {
        let mut keys = keys.borrow_mut();
        assert!(
            keys.is_none(),
            "item materialization capture is already active"
        );
        *keys = Some(Vec::new());
    });
    CATALOGUE_PARTS.with(|parts| *parts.borrow_mut() = Some(Vec::new()));
    let guard = CaptureGuard;
    let result = operation();
    let keys = MATERIALIZED_KEYS
        .with(|keys| keys.borrow_mut().take())
        .unwrap_or_default();
    let parts = CATALOGUE_PARTS
        .with(|parts| parts.borrow_mut().take())
        .unwrap_or_default();
    drop(guard);
    (result, keys, parts)
}

pub(crate) fn record_parts(
    namespace: precision_claims::NamespaceId,
    claims: bool,
    reads: bool,
    qualification: bool,
) {
    CATALOGUE_PARTS.with(|parts| {
        if let Some(parts) = parts.borrow_mut().as_mut() {
            parts.push((namespace, claims, reads, qualification));
        }
    });
}

pub(crate) fn record(source: &[u8], kind: u8, suffix: &[u8]) {
    MATERIALIZED_KEYS.with(|keys| {
        if let Some(keys) = keys.borrow_mut().as_mut() {
            let mut key = Vec::with_capacity(source.len() + 1 + suffix.len());
            key.extend_from_slice(source);
            key.push(kind);
            key.extend_from_slice(suffix);
            keys.push(key);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_releases_its_thread_state_on_unwind() {
        let failed =
            std::panic::catch_unwind(|| capture(|| -> () { panic!("intentional capture unwind") }));
        assert!(failed.is_err());
        let ((), keys, parts) = capture(|| record(b"source", 1, b"suffix"));
        assert_eq!(keys, [b"source\x01suffix".to_vec()]);
        assert_eq!(parts, []);
    }
}
