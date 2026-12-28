use bytes::Bytes;

macro_rules! message {
    () => {
        "the server stopped the operation"
    };
}

pub(crate) const MESSAGE: &str = message!();
/// Complete Connect JSON for the server's neutral stopped outcome.
const BODY: &[u8] = concat!(r#"{"code":"canceled","message":""#, message!(), r#""}"#).as_bytes();

pub(crate) fn body() -> Bytes {
    Bytes::from_static(BODY)
}

pub(crate) const fn length() -> u64 {
    BODY.len() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_cancellation_is_the_complete_connect_error() {
        let error = connectrpc::ConnectError::canceled(MESSAGE);
        assert_eq!(body(), error.to_json());
        assert_eq!(length(), body().len() as u64);
    }
}
