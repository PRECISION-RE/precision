//! SDK framing retains partial reads and keeps output independent of the input budget.

use std::time::Duration;

use precision_mcp::{McpTransport, McpTransportError};
use precision_resource_bounds::ResourceBounds;
use rmcp::RoleServer;
use rmcp::service::TxJsonRpcMessage;
use rmcp::transport::Transport;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PING: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";

#[tokio::test]
async fn cancelled_fragmented_receive_retains_every_buffered_byte() {
    let (server, mut client) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(server);
    let mut transport = McpTransport::builder()
        .read(reader)
        .write(writer)
        .bounds(&ResourceBounds::default())
        .build();
    let split = PING.len() / 2;
    client.write_all(&PING[..split]).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), transport.receive())
            .await
            .is_err()
    );
    client.write_all(&PING[split..]).await.unwrap();
    let message = tokio::time::timeout(Duration::from_secs(2), transport.receive())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(message).unwrap(),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"})
    );
    client.shutdown().await.unwrap();
    assert!(transport.receive().await.is_none());
}

#[tokio::test]
async fn oversized_frames_recover_through_the_actual_stream_transport() {
    let (server, mut client) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(server);
    let bounds = ResourceBounds::builder()
        .api_request_size_bytes(PING.len() as u64 - 1)
        .build();
    let mut transport = McpTransport::builder()
        .read(reader)
        .write(writer)
        .bounds(&bounds)
        .build();
    client.write_all(&vec![b'x'; 1024]).await.unwrap();
    client.write_all(b"\n").await.unwrap();
    client.write_all(PING).await.unwrap();
    let message = tokio::time::timeout(Duration::from_secs(2), transport.receive())
        .await
        .unwrap();
    assert!(message.is_some());
}

#[tokio::test]
async fn responses_can_exceed_request_budgets_and_close_is_idempotent() {
    let (server, client) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(server);
    let bounds = ResourceBounds::builder().api_request_size_bytes(1).build();
    let mut transport = McpTransport::builder()
        .read(reader)
        .write(writer)
        .bounds(&bounds)
        .build();
    let value = json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"x".repeat(1024)}]}});
    let response: TxJsonRpcMessage<RoleServer> = serde_json::from_value(value.clone()).unwrap();
    transport.send(response).await.unwrap();
    let mut client = BufReader::new(client);
    let mut line = String::new();
    client.read_line(&mut line).await.unwrap();
    assert!(line.len() > 1024);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&line).unwrap(),
        value
    );
    transport.close().await.unwrap();
    transport.close().await.unwrap();
    let response = serde_json::from_value(value).unwrap();
    assert!(matches!(
        transport.send(response).await,
        Err(McpTransportError::Closed)
    ));
}

#[tokio::test]
async fn output_failures_retain_the_sdk_and_io_source_chain() {
    use rmcp::transport::async_rw::JsonRpcMessageCodecError;
    use std::error::Error;

    let (server, client) = tokio::io::duplex(1024);
    drop(client);
    let (reader, writer) = tokio::io::split(server);
    let mut transport = McpTransport::builder()
        .read(reader)
        .write(writer)
        .bounds(&ResourceBounds::default())
        .build();
    let response = serde_json::from_value(json!({"jsonrpc":"2.0","id":1,"result":{}})).unwrap();
    let error = transport.send(response).await.unwrap_err();
    let source = error
        .source()
        .unwrap()
        .downcast_ref::<JsonRpcMessageCodecError>()
        .unwrap();
    let JsonRpcMessageCodecError::Io(io) = source else {
        panic!("the output failure must retain its I/O cause");
    };
    assert_eq!(io.kind(), std::io::ErrorKind::BrokenPipe);
}
