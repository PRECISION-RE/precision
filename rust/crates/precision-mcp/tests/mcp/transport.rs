//! SDK framing retains partial reads and keeps output independent of the input budget.

use std::collections::BTreeMap;
use std::time::Duration;

use precision_mcp::{McpTransport, McpTransportError};
use precision_resource_bounds::ResourceBounds;
use rmcp::service::TxJsonRpcMessage;
use rmcp::transport::Transport;
use rmcp::{RoleServer, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::support::Harness;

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

/// JSON-RPC code of a request whose parameters have a wrong shape.
const INVALID_PARAMS: i64 = -32602;

/// JSON-RPC code of a method the server does not have.
const METHOD_NOT_FOUND: i64 = -32601;

#[tokio::test]
async fn a_request_of_a_wrong_shape_gets_its_reply() {
    let harness = Harness::new().await;
    let (server_side, client_side) = tokio::io::duplex(1 << 16);
    let (reader, writer) = tokio::io::split(server_side);
    let transport = McpTransport::builder()
        .read(reader)
        .write(writer)
        .bounds(&ResourceBounds::default())
        .build();
    let server = harness.another_server();
    tokio::spawn(async move {
        let running = server.serve(transport).await.unwrap();
        running.waiting().await.unwrap();
    });
    let (replies, mut requests) = tokio::io::split(client_side);
    let mut replies = BufReader::new(replies).lines();
    let initialize = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-11-25",
        "capabilities":{"extensions":{"io.modelcontextprotocol/tasks":{}}},
        "clientInfo":{"name":"raw","version":"0"},
    }});
    requests
        .write_all(format!("{initialize}\n").as_bytes())
        .await
        .unwrap();
    let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    requests
        .write_all(format!("{ready}\n").as_bytes())
        .await
        .unwrap();
    let asked = [
        (3, r#""method":"tasks/get","params":[]"#, INVALID_PARAMS),
        (4, r#""method":"tools/list","params":[]"#, INVALID_PARAMS),
        (
            5,
            r#""method":"tasks/get","params":{"taskId":5}"#,
            INVALID_PARAMS,
        ),
        (
            6,
            r#""method":"tasks/cancel","params":"all""#,
            INVALID_PARAMS,
        ),
        (7, r#""method":"tasks/get""#, INVALID_PARAMS),
        (
            8,
            r#""method":"nothing/here","params":[]"#,
            METHOD_NOT_FOUND,
        ),
        (9, r#""method":"tools/call","params":[]"#, INVALID_PARAMS),
    ];
    for (id, request, _) in asked {
        requests
            .write_all(format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},{request}}}\n").as_bytes())
            .await
            .unwrap();
    }

    let mut codes = BTreeMap::new();
    while codes.len() < asked.len() {
        let line = tokio::time::timeout(Duration::from_secs(5), replies.next_line())
            .await
            .unwrap_or_else(|_| panic!("requests without a reply, answered: {codes:?}"))
            .unwrap()
            .unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        if reply["id"] != json!(1) {
            codes.insert(
                reply["id"].as_i64().unwrap(),
                reply["error"]["code"].clone(),
            );
        }
    }

    for (id, request, code) in asked {
        assert_eq!(codes[&id], json!(code), "{request}");
    }
}
