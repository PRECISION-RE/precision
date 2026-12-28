use std::error::Error;
use std::fmt;

/// Failure of the engine below the store, kept as the source of the typed error that reports it.
#[derive(Debug)]
pub struct BackendError(Box<dyn Error + Send + Sync>);

impl BackendError {
    /// Wraps the error of the engine.
    pub fn new(source: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(source))
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the storage engine failed: {}", self.0)
    }
}

impl Error for BackendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.0.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io;

    use super::BackendError;

    #[test]
    fn the_engine_error_is_the_source_and_its_message_is_shown() {
        let error = BackendError::new(io::Error::other("disk gone"));
        assert!(error.to_string().contains("disk gone"));
        assert_eq!(error.source().unwrap().to_string(), "disk gone");
    }
}
