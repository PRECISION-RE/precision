use super::{ProviderAttestationError, StoredReport, StoredReportIdentity};

/// What the store holds for one report request.
#[derive(Debug)]
pub enum StoredReportRead {
    /// The report the caller holds is still the stored one; nothing was decoded.
    Held,
    /// The same bytes were stored again. Subsequent reads can rely on their new write order.
    Rewritten(Box<StoredReportIdentity>),
    /// The held report is not the current one by its stamp, and the request asked for no read.
    NotHeld,
    /// The stored report, decoded by this read.
    Read(Box<StoredReport>),
    /// No stored report answers the request under the current facts.
    Missing,
    /// A provider has no attestation, so no report is ever stored or read under this composition.
    Unattested(ProviderAttestationError),
}
