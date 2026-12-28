use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::InputIdentity;
use precision_journal::{AnalysisRevision, AnalysisRevisionConflict};
use precision_operations::StoredReportIdentity;
use serde::{Deserialize, Serialize};

use crate::errors::constants::PAGE_TOKEN_REMEDY;
use crate::errors::{QueryPageError, with_remedy};

/// What a page token of a focused query was issued under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QueryPageBinding {
    request: InputIdentity,
    revision: AnalysisRevision,
    report: InputIdentity,
}

impl QueryPageBinding {
    /// The binding of a page of `operation` asked with `request`, answered from `report` under `revision`.
    ///
    /// `request` holds every field that selects or orders rows, and none of the page fields.
    ///
    /// # Errors
    ///
    /// `internal` when the request or the report identity cannot be encoded.
    pub(crate) fn new(
        operation: &str,
        request: &impl Serialize,
        report: &StoredReportIdentity,
        revision: AnalysisRevision,
    ) -> Result<Self, ConnectError> {
        Ok(Self {
            request: Self::digest(&(operation, request))?,
            revision,
            report: Self::digest(&(report.key(), report.content()))?,
        })
    }

    /// Accepts a token issued under `issued` for a page under this binding.
    ///
    /// # Errors
    ///
    /// `aborted`, with the [`QueryPageError`] that names what changed.
    pub(crate) fn accept(&self, issued: &Self) -> Result<(), ConnectError> {
        let stale = if issued.request != self.request {
            QueryPageError::OtherRequest
        } else if issued.revision != self.revision {
            QueryPageError::ViewMoved(
                AnalysisRevisionConflict::builder()
                    .expected(issued.revision)
                    .actual(self.revision)
                    .build(),
            )
        } else if issued.report != self.report {
            QueryPageError::ReportReplaced
        } else {
            return Ok(());
        };
        Err(with_remedy(
            ConnectError::new(ErrorCode::Aborted, stale.to_string()).with_source(stale),
            PAGE_TOKEN_REMEDY,
        ))
    }

    /// The digest a binding names `value` by.
    ///
    /// # Errors
    ///
    /// `internal` when the value cannot be encoded.
    pub(super) fn digest(value: &impl Serialize) -> Result<InputIdentity, ConnectError> {
        precision_project_format::encode_record(value)
            .map(|bytes| InputIdentity::of_content(&bytes))
            .map_err(crate::ErrorCodes::internal)
    }
}
