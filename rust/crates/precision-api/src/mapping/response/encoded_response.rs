use std::marker::PhantomData;

use bytes::Bytes;
use connectrpc::{CodecFormat, ConnectError, Encodable, ErrorCode};

use super::ResponseEncoding;

/// Complete admitted wire body under its authoritative response codec.
#[derive(Debug)]
pub(crate) struct EncodedResponse<Message> {
    bytes: Bytes,
    encoding: ResponseEncoding,
    message: PhantomData<fn() -> Message>,
}

impl<Message> EncodedResponse<Message> {
    pub(crate) fn new(bytes: Bytes, encoding: ResponseEncoding) -> Self {
        Self {
            bytes,
            encoding,
            message: PhantomData,
        }
    }
}

impl<Message> Encodable<Message> for EncodedResponse<Message> {
    fn encode(&self, codec: CodecFormat) -> Result<Bytes, ConnectError> {
        if self.encoding.is_json() != matches!(codec, CodecFormat::Json)
            || !matches!(codec, CodecFormat::Proto | CodecFormat::Json)
        {
            return Err(ConnectError::new(
                ErrorCode::Internal,
                "native reply codec differs from its admitted encoding",
            ));
        }
        Ok(self.bytes.clone())
    }
}
