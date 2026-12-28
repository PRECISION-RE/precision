/// A serialized wire length cannot be represented by the response byte counter.
#[derive(Debug, thiserror::Error)]
#[error("wire byte count {previous} plus {additional} overflows")]
pub(in super::super) struct WireLengthOverflow {
    pub(in super::super) previous: u64,
    pub(in super::super) additional: u64,
}
