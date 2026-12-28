use thiserror::Error;

use super::constants::ERROR_BYTES;

#[derive(Debug, PartialEq, Eq, Error)]
#[error("consumer retained its original inline diagnostic")]
pub(super) struct ConsumerError(pub(super) [u8; ERROR_BYTES]);
