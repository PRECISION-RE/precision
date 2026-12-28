use std::io::{self, Write};
use std::sync::{Arc, Mutex};

/// Captured diagnostics for API error-boundary regressions.
#[derive(Debug, Clone, Default)]
pub(crate) struct TestErrorLog(Arc<Mutex<Vec<u8>>>);

impl TestErrorLog {
    pub(crate) fn capture<T>(&self, action: impl FnOnce() -> T) -> T {
        let output = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || output.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, action)
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for TestErrorLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
