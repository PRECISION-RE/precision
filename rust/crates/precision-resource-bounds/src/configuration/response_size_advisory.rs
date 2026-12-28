/// An advice on the api-response-size limit, reported as a warning and never a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseSizeAdvisory {
    /// The response limit is above the pass memory limit, which bounds what a response can hold.
    AbovePassMemory {
        /// Configured api-response-size, in bytes.
        response_size: u64,
        /// Configured pass-memory, in bytes.
        pass_memory: u64,
    },
    /// The response limit is below the request limit, so a request admitted by its own bound cannot be answered.
    BelowRequestSize {
        /// Configured api-response-size, in bytes.
        response_size: u64,
        /// Configured api-request-size, in bytes.
        request_size: u64,
    },
}
