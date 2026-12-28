use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use rmcp::RoleServer;
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::{Transport, async_rw::JsonRpcMessageCodec};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex;
use tokio_util::codec::{FramedRead, FramedWrite};

use super::{McpTransportError, request_codec::RequestCodec};

type Writer<W> = FramedWrite<W, JsonRpcMessageCodec<TxJsonRpcMessage<RoleServer>>>;

/// SDK-owned MCP stream framing with a configurable incoming line budget.
///
/// Malformed and oversized lines are reported and discarded until the next valid frame.
/// Response sizes are independent of the incoming request budget.
pub struct McpTransport<R, W> {
    read: FramedRead<R, RequestCodec>,
    write: Arc<Mutex<Option<Writer<W>>>>,
}

impl<R, W> std::fmt::Debug for McpTransport<R, W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("McpTransport")
            .finish_non_exhaustive()
    }
}

#[bon::bon]
impl<R, W> McpTransport<R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    /// A stream pair bounded before JSON construction by the configured request budget.
    #[must_use]
    #[builder]
    pub fn new(read: R, write: W, bounds: &ResourceBounds) -> Self {
        let limit =
            usize::try_from(bounds.limit(ResourceBound::ApiRequestSize)).unwrap_or(usize::MAX);
        Self {
            read: FramedRead::new(read, RequestCodec::new(limit)),
            write: Arc::new(Mutex::new(Some(FramedWrite::new(
                write,
                JsonRpcMessageCodec::default(),
            )))),
        }
    }
}

impl<R, W> Transport<RoleServer> for McpTransport<R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    type Error = McpTransportError;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let output = Arc::clone(&self.write);
        async move {
            let mut writer = output.lock().await;
            writer
                .as_mut()
                .ok_or(McpTransportError::Closed)?
                .send(message)
                .await
                .map_err(|source| McpTransportError::Output { source })
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        match self.read.next().await {
            Some(Ok(message)) => Some(message),
            Some(Err(error)) => {
                tracing::warn!(%error, "MCP input stream failed; closing reception");
                None
            }
            None => None,
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        if let Some(mut writer) = self.write.lock().await.take() {
            writer
                .close()
                .await
                .map_err(|source| McpTransportError::Output { source })?;
        }
        Ok(())
    }
}
