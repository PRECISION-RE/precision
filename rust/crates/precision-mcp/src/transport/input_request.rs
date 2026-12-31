use rmcp::model::{
    ClientJsonRpcMessage, ClientNotification, ClientRequest, ClientResult, CustomRequest,
    JsonRpcMessage, JsonRpcRequest,
};
use serde::Deserialize;
use serde_json::Value;

/// Keep the SDK's envelope checks on every frame, including requests it cannot dispatch.
pub(super) type InputMessage = JsonRpcMessage<InputRequest, ClientResult, ClientNotification>;

/// The SDK only decodes object parameters. An identified request with other parameters still needs a reply.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum InputRequest {
    Standard(Box<ClientRequest>),
    InvalidParameters { method: String, params: Value },
}

impl InputRequest {
    /// A custom request is what the server answers with the refusal of its parameters or of its method.
    fn into_request(self) -> ClientRequest {
        match self {
            Self::Standard(request) => *request,
            Self::InvalidParameters { method, params } => {
                ClientRequest::CustomRequest(CustomRequest::new(method, Some(params)))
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
