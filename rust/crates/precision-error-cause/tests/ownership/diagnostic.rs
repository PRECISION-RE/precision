use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(thiserror::Error)]
pub(super) struct Diagnostic(pub(super) Arc<AtomicUsize>);

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let flags = format!(
            "alternate={} plus={} minus={} zero={}",
            formatter.alternate(),
            formatter.sign_plus(),
            formatter.sign_minus(),
            formatter.sign_aware_zero_pad(),
        );
        formatter.pad(&flags)
    }
}

impl fmt::Debug for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Diagnostic").field(&31_u32).finish()
    }
}

impl Drop for Diagnostic {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
