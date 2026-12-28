use precision_binary_model::{AddressError, InputIdentity, StageAddress, StageRange};
use precision_claims::FunctionBodyError;
use precision_function_bodies::FunctionBodyContentError;
use precision_pass_host::PassStop;

/// Original input binding, complete mapped backing or cumulative admission refusal.
#[derive(Debug, thiserror::Error)]
pub enum LoadedBodyContentError {
    /// Actual retained bytes differ from the loaded image's declared input identity.
    #[error("loaded input identity is {found}, expected {expected}")]
    InputIdentity {
        /// Input identity retained by the loaded image.
        expected: InputIdentity,
        /// Identity of every actual retained input byte.
        found: InputIdentity,
    },
    /// A requested runtime byte has no original file mapping.
    #[error("loaded body address {address:?} is not file backed")]
    Unmapped {
        /// First requested runtime address without backing.
        address: StageAddress,
    },
    /// The original file does not retain every requested mapped byte.
    #[error("loaded body file backing {range:?} is incomplete")]
    Truncated {
        /// Complete requested original file range.
        range: StageRange,
    },
    /// Original file backing cannot be indexed on this host.
    #[error("loaded body file backing {range:?} cannot be indexed")]
    HostRange {
        /// Complete requested original file range.
        range: StageRange,
    },
    /// The distinguished entry disagrees with canonical geometry.
    #[error("loaded body geometry could not be admitted")]
    Geometry(#[from] FunctionBodyError),
    /// A complete translated range cannot be represented.
    #[error("loaded body range could not be represented")]
    Address(#[from] AddressError),
    /// Shared complete backing/content admission refusal.
    #[error("loaded body content could not be admitted")]
    Content(#[source] FunctionBodyContentError),
    /// Original deadline or cumulative admission refusal.
    #[error("loaded body admission stopped")]
    Stopped(#[from] PassStop),
}

impl From<FunctionBodyContentError> for LoadedBodyContentError {
    /// A stopped body admission is the cooperative stop, every other refusal stays content.
    fn from(error: FunctionBodyContentError) -> Self {
        match error {
            FunctionBodyContentError::Stopped(stop) => Self::Stopped(stop),
            other => Self::Content(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_pass_host::PassStop;

    use super::{FunctionBodyContentError, LoadedBodyContentError};

    #[test]
    fn a_stopped_body_admission_is_the_cooperative_stop() {
        let stop = PassStop::DeadlineReached;
        let error = LoadedBodyContentError::from(FunctionBodyContentError::Stopped(stop));
        assert!(matches!(error, LoadedBodyContentError::Stopped(_)));
    }
}
