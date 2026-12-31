use bytes::BytesMut;
use precision_resource_bounds::ResourceBound;
use rmcp::RoleServer;
use rmcp::service::RxJsonRpcMessage;
use rmcp::transport::async_rw::{JsonRpcMessageCodec, JsonRpcMessageCodecError};
use tokio_util::codec::Decoder;

use super::input_request::{InputMessage, into_message};

/// Bounded SDK framing with visible refusals and newline resynchronization.
pub(super) struct RequestCodec {
    inner: JsonRpcMessageCodec<InputMessage>,
}

impl RequestCodec {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            inner: JsonRpcMessageCodec::new_with_max_length(limit),
        }
    }
}

impl Decoder for RequestCodec {
    type Item = RxJsonRpcMessage<RoleServer>;
    type Error = JsonRpcMessageCodecError;

    fn decode(&mut self, bytes: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        loop {
            let before = bytes.len();
            match self.inner.decode(bytes) {
                Err(JsonRpcMessageCodecError::MaxLineLengthExceeded) => {
                    tracing::warn!(
                        bound = ResourceBound::ApiRequestSize.name(),
                        limit = self.inner.max_length(),
                        "MCP input line exceeds its request budget; discarding the line"
                    );
                }
                Err(JsonRpcMessageCodecError::Serde(error)) => {
                    tracing::warn!(%error, "MCP input line is malformed; discarding the line");
                }
                Ok(None) if bytes.len() < before => {}
                outcome => return outcome.map(|frame| frame.map(into_message)),
            }
        }
    }

    fn decode_eof(&mut self, bytes: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        let decoded = self.decode(bytes)?;
        if decoded.is_none() {
            bytes.clear();
        }
        Ok(decoded)
    }
}

#[cfg(test)]
mod tests {
    use bytes::BytesMut;
    use rmcp::model::{JsonRpcMessage, NumberOrString};
    use tokio_util::codec::Decoder;

    use super::RequestCodec;

    const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

    #[test]
    fn exact_line_budgets_include_carriage_returns() {
        for ending in ["\n", "\r\n"] {
            let limit = PING.len() + ending.len() - 1;
            let mut codec = RequestCodec::new(limit);
            let mut bytes = BytesMut::from(format!("{PING}{ending}").as_bytes());
            assert!(codec.decode(&mut bytes).unwrap().is_some());
            assert_eq!(bytes.as_ref(), b"");
        }
    }

    #[test]
    fn oversized_unterminated_input_is_discarded_before_parsing_and_recovers() {
        let mut codec = RequestCodec::new(PING.len());
        let mut bytes = BytesMut::from(&vec![b'x'; 4096][..]);
        assert!(codec.decode(&mut bytes).unwrap().is_none());
        assert_eq!(bytes.as_ref(), b"");
        bytes.extend_from_slice(format!("\n{PING}\n").as_bytes());
        assert!(codec.decode(&mut bytes).unwrap().is_some());
        assert_eq!(bytes.as_ref(), b"");
    }

    #[test]
    fn complete_oversized_lines_and_malformed_frames_do_not_hide_a_valid_successor() {
        let mut codec = RequestCodec::new(PING.len());
        let mut bytes = BytesMut::from(&b"\xff\nnot-json\n\n"[..]);
        bytes.extend_from_slice(&vec![b'x'; PING.len() + 1]);
        bytes.extend_from_slice(format!("\n{PING}\n").as_bytes());
        assert!(codec.decode(&mut bytes).unwrap().is_some());
        assert_eq!(bytes.as_ref(), b"");
    }

    #[test]
    fn incomplete_eof_frames_are_discarded_and_complete_frames_survive() {
        let mut codec = RequestCodec::new(PING.len());
        let mut partial = BytesMut::from(PING.as_bytes());
        assert!(codec.decode_eof(&mut partial).unwrap().is_none());
        assert_eq!(partial.as_ref(), b"");
        let mut complete = BytesMut::from(format!("{PING}\n").as_bytes());
        assert!(codec.decode_eof(&mut complete).unwrap().is_some());
        assert!(codec.decode_eof(&mut complete).unwrap().is_none());
    }

    #[test]
    fn a_request_whose_parameters_have_a_wrong_shape_is_still_a_request() {
        let mut bytes = BytesMut::from(
            &b"{\"jsonrpc\":\"2.0\",\"id\":13,\"method\":\"other\",\"params\":[]}\n"[..],
        );
        let mut codec = RequestCodec::new(bytes.len());

        let next = codec.decode(&mut bytes).unwrap().unwrap();

        let JsonRpcMessage::Request(request) = next else {
            panic!("a request is expected: {next:?}");
        };
        assert_eq!(request.id, NumberOrString::Number(13));
    }

    #[test]
    fn only_a_request_with_a_valid_envelope_can_reach_the_tool_parameter_validator() {
        let mut bytes = BytesMut::new();
        for line in [
            r#"{"jsonrpc":"1.0","id":9,"method":"tools/call","params":[]}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":[],"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":[],"error":{}}"#,
            r#"{"jsonrpc":"2.0","id":{},"method":"tools/call","params":[]}"#,
            r#"{"jsonrpc":"2.0","method":"tools/call","params":[]}"#,
            r#"["2.0",12,"tools/call",[]]"#,
            PING,
        ] {
            bytes.extend_from_slice(line.as_bytes());
            bytes.extend_from_slice(b"\n");
        }
        let mut codec = RequestCodec::new(bytes.len());
        let next = codec.decode(&mut bytes).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(next).unwrap(),
            serde_json::from_str::<serde_json::Value>(PING).unwrap()
        );
        assert!(bytes.is_empty());
    }
}
