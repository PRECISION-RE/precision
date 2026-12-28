use precision_journal::AnalysisRevisionConflict;
use thiserror::Error;

/// Why a page token no longer continues the listing it was issued by.
#[derive(Debug, Error)]
pub(crate) enum QueryPageError {
    /// The token was issued for another request.
    #[error("the page token was issued for another request: read the first page again")]
    OtherRequest,
    /// The analysis view moved since the token was issued.
    #[error("the analysis view changed since the page token was issued: read the first page again")]
    ViewMoved(#[source] AnalysisRevisionConflict),
    /// Another report is stored since the token was issued.
    #[error("the stored report changed since the page token was issued: read the first page again")]
    ReportReplaced,
}
