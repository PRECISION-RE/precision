/// Prepared typed response-byte offer with the request body sent to the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseBudgetRequest {
    body: String,
    offered_bytes: Option<u64>,
}
impl ResponseBudgetRequest {
    pub(super) fn new(body: String, offered_bytes: Option<u64>) -> Self {
        Self {
            body,
            offered_bytes,
        }
    }
    /// Prepared `ProtoJSON` request, or the original malformed body.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }
    /// Complete valid typed offer; absent when the request remains for server validation.
    #[must_use]
    pub const fn offered_bytes(&self) -> Option<u64> {
        self.offered_bytes
    }
    /// Owned prepared request body.
    #[must_use]
    pub fn into_body(self) -> String {
        self.body
    }
}
