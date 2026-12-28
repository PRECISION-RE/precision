use rmcp::model::{
    CallToolRequestMethod, ClientJsonRpcMessage, ClientNotification, ClientRequest, ClientResult,
    ConstString, CustomRequest, JsonRpcMessage, JsonRpcRequest,
};
use serde::Deserialize;
use serde_json::Value;

/// Keep the SDK's envelope checks on every frame, including requests it cannot dispatch.
pub(super) type InputMessage = JsonRpcMessage<InputRequest, ClientResult, ClientNotification>;

/// The SDK only decodes object parameters. An identified tool call with invalid parameters still needs a reply.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum InputRequest {
    Standard(Box<ClientRequest>),
    InvalidToolCall {
        method: CallToolRequestMethod,
        params: Value,
    },
}

impl InputRequest {
    /// The SDK rejects a custom `tools/call` request with `InvalidParams` before it can reach a tool.
    fn into_request(self) -> ClientRequest {
        match self {
            Self::Standard(request) => *request,
            Self::InvalidToolCall { method, params } => {
                ClientRequest::CustomRequest(CustomRequest::new(method.as_str(), Some(params)))
            }
        }
    }
}

pub(super) fn into_message(message: InputMessage) -> ClientJsonRpcMessage {
    match message {
        JsonRpcMessage::Request(request) => JsonRpcMessage::Request(JsonRpcRequest::new(
            request.id,
            request.request.into_request(),
        )),
        JsonRpcMessage::Notification(note) => JsonRpcMessage::Notification(note),
        JsonRpcMessage::Response(response) => JsonRpcMessage::Response(response),
        JsonRpcMessage::Error(error) => JsonRpcMessage::Error(error),
    }
}
