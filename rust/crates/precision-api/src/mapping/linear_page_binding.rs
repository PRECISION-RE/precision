use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

use super::QueryPageBinding;
use crate::errors::constants::PAGE_TOKEN_REMEDY;
use crate::errors::{QueryPageError, with_remedy};

/// What a page token of a linear disassembly was issued under.
///
/// The bytes of a section follow from the identity of the input, so the request names everything the pages hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LinearPageBinding {
    request: InputIdentity,
}

impl LinearPageBinding {
    /// The binding of a page of the disassembly of `section` of `input`.
    ///
    /// # Errors
    ///
    /// `internal` when the request cannot be encoded.
    pub(crate) fn new(input: InputIdentity, section: &str) -> Result<Self, ConnectError> {
        Ok(Self {
            request: QueryPageBinding::digest(&("disassemble-linear", input, section))?,
        })
    }

    /// Accepts a token issued under `issued` for a page under this binding.
    ///
    /// # Errors
    ///
    /// `aborted` for a token of another request.
    pub(crate) fn accept(&self, issued: &Self) -> Result<(), ConnectError> {
        if issued == self {
            return Ok(());
        }
        let stale = QueryPageError::OtherRequest;
        Err(with_remedy(
            ConnectError::new(ErrorCode::Aborted, stale.to_string()).with_source(stale),
            PAGE_TOKEN_REMEDY,
        ))
    }
}
