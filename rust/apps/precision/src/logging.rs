use tracing_subscriber::fmt;

use crate::configuration::LogLevel;
use crate::error::ApplicationError;

/// Library events written to standard error at the configured level.
///
/// Standard output carries command answers and the MCP protocol.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Logging;

impl Logging {
    /// Installs the subscriber for this process at `level`.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Logging`] when a subscriber is already installed.
    pub(crate) fn install(level: LogLevel) -> Result<(), ApplicationError> {
        let subscriber = fmt()
            .with_max_level(level.filter())
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .finish();
        tracing::subscriber::set_global_default(subscriber).map_err(ApplicationError::Logging)
    }
}
