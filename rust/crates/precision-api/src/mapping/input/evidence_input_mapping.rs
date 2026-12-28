use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::InputIdentity;
use precision_claims::EvidenceAddress;
use precision_journal::EvidencePosition;

use crate::mapping::PageToken;

/// Evidence address and page token admission at the operation boundary.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EvidenceInputMapping;

impl EvidenceInputMapping {
    /// Strict lowercase evidence address with its typed parse refusal.
    ///
    /// # Errors
    /// `InvalidArgument` naming the address that does not parse.
    pub(crate) fn address(text: &str) -> Result<EvidenceAddress, ConnectError> {
        text.parse::<InputIdentity>()
            .map(EvidenceAddress::new)
            .map_err(|error| {
                ConnectError::new(
                    ErrorCode::InvalidArgument,
                    "the evidence address is invalid",
                )
                .with_source(error)
            })
    }

    /// Record named by a page token of `address`, the record the next page starts after; an absent token
    /// names no record, so the first page starts at the first record.
    ///
    /// # Errors
    /// `InvalidArgument` for a token that is not issued for this evidence or does not name a record.
    pub(crate) fn after(
        address: EvidenceAddress,
        token: &str,
    ) -> Result<Option<EvidencePosition>, ConnectError> {
        let invalid = || {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                "the page token does not name a record of this evidence",
            )
        };
        let Some(cursor) = PageToken::<String>::read(token)? else {
            return Ok(None);
        };
        if cursor.binding != address.identity().to_string() {
            return Err(invalid());
        }
        EvidencePosition::parse(&cursor.after)
            .map(Some)
            .ok_or_else(invalid)
    }
}
