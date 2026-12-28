/// Complete rooted-reference and consulted-return qualification interpretation.
pub(crate) const QUALIFICATION_DOMAIN: &[u8] =
    b"precision.native.rooted-reference-return-decisions.v1";

pub(super) const IDENTITY_SCHEMA: u32 = 1;
pub(super) const NATIVE_REPORT_SCHEMA: u32 = 1;

/// Pass identity of a stored report read: distinct from the analyzer, which a crashed read never disables.
pub(super) const STORED_REPORT_READ_PASS_NAME: &str = "stored-report-read";

/// Analysis-semantics version of the native composition: the static analysis walk and seeds, qualification, the
/// decoder, the loader, the metadata and their locked dependencies.
///
/// Native claims and their namespaces carry this version, so a product release that keeps the semantics keeps the
/// identifiers. The complete native receipt binds this version to the analysis output.
pub const ANALYSIS_SEMANTICS_VERSION: &str = "0.0.25";
