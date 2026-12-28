use super::QueryView;

/// What a query finds for the analysis it names.
#[derive(Debug)]
pub enum ReportLookup {
    /// A stored report answers.
    Found(QueryView),
    /// No stored report answers under the current facts.
    Missing,
    /// A provider has no attestation, so no report is ever stored or read by this build.
    Unattested(precision_journal::ProviderAttestationError),
}
