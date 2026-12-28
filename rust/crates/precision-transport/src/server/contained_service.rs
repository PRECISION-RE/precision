use tower::ServiceBuilder;
use tower_http::catch_panic::{CatchPanic, CatchPanicLayer};

use super::panic_response::PanicResponder;

/// `service` with every panic of a handler turned into a response, so that no handler brings a connection down.
pub fn contain_panics<S>(service: S) -> CatchPanic<S, PanicResponder> {
    ServiceBuilder::new()
        .layer(CatchPanicLayer::custom(PanicResponder))
        .service(service)
}
