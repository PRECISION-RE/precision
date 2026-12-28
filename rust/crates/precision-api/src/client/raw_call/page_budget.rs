use super::{RawCall, ResourceBound, ResourceBounds, Value};

/// The page offer uses the same optional integer decoder as the generated requests.
#[derive(serde::Deserialize)]
struct PageBudget {
    #[serde(
        default,
        rename = "maxPageBytes",
        alias = "max_page_bytes",
        with = "buffa::json_helpers::opt_uint64"
    )]
    bytes: Option<u64>,
}

impl RawCall {
    /// The page size in bytes offered by the caller, before the client and server apply their own limits.
    #[must_use]
    pub fn offered_page_bytes(body: &str) -> Option<u64> {
        serde_json::from_str::<PageBudget>(body).ok()?.bytes
    }

    /// Keep a smaller offer in its original spelling. Invalid requests belong to the server's decoder.
    pub(super) fn with_page_budget(body: &str, bounds: &ResourceBounds) -> String {
        let Ok(offer) = serde_json::from_str::<PageBudget>(body) else {
            return body.to_owned();
        };
        let configured = bounds.limit(ResourceBound::ApiResponseSize);
        if offer.bytes.is_some_and(|bytes| bytes <= configured) {
            return body.to_owned();
        }
        let Ok(Value::Object(mut request)) = serde_json::from_str::<Value>(body) else {
            return body.to_owned();
        };
        request.remove("max_page_bytes");
        request.insert("maxPageBytes".to_owned(), Value::from(configured));
        Value::Object(request).to_string()
    }
}
