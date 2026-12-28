use crate::AdmittedReadCertificate;
use precision_claims::Claim;
use precision_static_analysis::NativeQualification;

/// Complete hosted namespace output before journal publication.
#[derive(Debug, bon::Builder)]
pub(super) struct PreparedNamespace {
    pub(crate) claims: Vec<Claim>,
    pub(crate) reads: AdmittedReadCertificate,
    pub(crate) qualification: NativeQualification,
}
