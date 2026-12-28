use std::any::Any;

use bytes::Bytes;
use http::{Response, StatusCode, header};
use http_body_util::Full;
use tower_http::catch_panic::ResponseForPanic;

use crate::constants::{ERROR_CONTENT_TYPE, PANIC_RESPONSE_BODY};

/// Turns the panic of a request handler into a response: a Connect error of the code internal, so that the client
/// sees a typed error and the connection stays up.
#[derive(Debug, Clone, Copy)]
pub struct PanicResponder;

impl ResponseForPanic for PanicResponder {
    type ResponseBody = Full<Bytes>;

    fn response_for_panic(
        &mut self,
        payload: Box<dyn Any + Send + 'static>,
    ) -> Response<Self::ResponseBody> {
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                payload
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_owned())
            })
            .unwrap_or_else(|| "a handler panicked".to_owned());
        tracing::error!(%message, "a request handler panicked");
        let mut response = Response::new(Full::new(Bytes::from_static(
            PANIC_RESPONSE_BODY.as_bytes(),
        )));
        *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static(ERROR_CONTENT_TYPE),
        );
        response
    }
}
