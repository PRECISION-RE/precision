use bytes::Bytes;
use connectrpc::client::{ClientTransport, full_body};
use http::{Request, Response, header};
use http_body_util::BodyExt;
use precision_api::AttributionHeaders;
use precision_attribution::AttributionRecord;
use precision_transport::LocalBody;

/// Original unary HTTP status, headers and body under explicit codec/compression negotiation.
pub(in crate::native_analysis) async fn native_http_call(
    transport: &impl ClientTransport<Error = connectrpc::ConnectError, ResponseBody = LocalBody>,
    who: &AttributionRecord,
    path: &str,
    body: &[u8],
    json: bool,
    gzip: bool,
) -> Response<Bytes> {
    let mut request = Request::post(path)
        .header(
            header::CONTENT_TYPE,
            if json {
                "application/json"
            } else {
                "application/proto"
            },
        )
        .header("connect-protocol-version", "1");
    if gzip {
        request = request.header(header::ACCEPT_ENCODING, "gzip");
    }
    request
        .headers_mut()
        .unwrap()
        .extend(AttributionHeaders::write(who).unwrap());
    let request = request
        .body(full_body(Bytes::copy_from_slice(body)))
        .unwrap();
    let response = transport.send(request).await.unwrap();
    let (parts, body) = response.into_parts();
    Response::from_parts(parts, body.collect().await.unwrap().to_bytes())
}
