use thiserror::Error;

/// The immutable return-fact view did not replay its admitted cardinality.
#[derive(Debug, Error)]
#[error("return-fact replay differed from its admitted {expected} addresses")]
pub(super) struct ReturnFactReplayError {
    pub(super) expected: usize,
}
