use std::{error::Error, fmt};

use super::constants::INTERNAL_ERROR_MESSAGE;

/// Borrowed diagnostic stream with explicit public masking.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ErrorDiagnostic<'a> {
    Chain(&'a dyn Error),
    StoredReport(&'a dyn Error),
    GenericInternal,
}

impl fmt::Display for ErrorDiagnostic<'_> {
    fn fmt(&self, writer: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GenericInternal => writer.write_str(INTERNAL_ERROR_MESSAGE),
            // The decoder may quote an untrusted key or value from the stored bytes.
            Self::StoredReport(error) => write!(writer, "{error}"),
            Self::Chain(error) => {
                write!(writer, "{error}")?;
                let mut cause = error.source();
                while let Some(source) = cause {
                    write!(writer, ": {source}")?;
                    cause = source.source();
                }
                Ok(())
            }
        }
    }
}
