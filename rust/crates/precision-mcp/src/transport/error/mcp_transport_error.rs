use rmcp::transport::async_rw::JsonRpcMessageCodecError;
use thiserror::Error;

/// A failed output operation on the bounded MCP transport.
#[derive(Debug, Error)]
pub enum McpTransportError {
    /// The transport's writer has been closed.
    #[error("the MCP output is closed")]
    Closed,
    /// The SDK encoder or underlying output stream failed.
    #[error("MCP output failed")]
    Output {
        /// Typed SDK encoding or I/O failure.
        #[source]
        source: JsonRpcMessageCodecError,
    },
}
