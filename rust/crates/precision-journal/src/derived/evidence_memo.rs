use precision_claims::{
    EvidenceAddress, EvidenceDigest, NamespaceEvidence, NamespaceId, NativeQualification,
    ReadCertificate,
};
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredObjectModel, StoredScalar, encode_evidence_unbounded, namespace_evidence_digest,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

use crate::{DerivedError, JournalError};

/// Root address and content digest of one qualified namespace's evidence.
///
/// Computed once at publication and kept in the namespace header, so a listing reads both values instead of
/// encoding the evidence again.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[wire(view = NamespaceEvidenceMemoView)]
#[wire_source(error = NamespaceEvidenceMemoSourceError)]
pub(crate) struct NamespaceEvidenceMemo {
    /// Root address of the chunked evidence of the namespace.
    address: EvidenceAddress,
    /// Codec-independent content digest of the namespace evidence.
    digest: EvidenceDigest,
}

impl StoredObjectModel<2> for NamespaceEvidenceMemo {
    const MEMBERS: [&'static str; 2] = ["address", "digest"];
    const FIXED_SCALARS: Option<&'static [StoredScalar; 2]> = Some(&[StoredScalar::Sha256; 2]);

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        if index >= Self::MEMBERS.len() {
            return Ok(None);
        }
        let literal_emission = emission.as_mut().map(|(mode, sink)| {
            let sink: &mut dyn EmissionSink = &mut **sink;
            (*mode, sink)
        });
        if let Some(projected) = members.project_sha256_literal(index, false, literal_emission)? {
            return Ok(Some(projected));
        }
        let projected = if index == 0 {
            members.project_field::<EvidenceAddress>(index, emission)
        } else {
            members.project_field::<EvidenceDigest>(index, emission)
        };
        projected.map_err(|failure| {
            failure.map_domain(|source| {
                let source = Box::new(ModelProjectionError::Domain { source });
                let source = if index == 0 {
                    NamespaceEvidenceMemoSourceError::Field0 { source }
                } else {
                    NamespaceEvidenceMemoSourceError::Field1 { source }
                };
                ObjectModelError::Members(CollectionSourceError::Element { index, source })
            })
        })
    }
}

impl NamespaceEvidenceMemo {
    /// Address and digest of the evidence that the reads and qualification of one namespace form.
    ///
    /// # Errors
    ///
    /// Refused encoding of the evidence content.
    pub(crate) fn of(
        namespace: NamespaceId,
        reads: &ReadCertificate,
        qualification: &NativeQualification,
    ) -> Result<Self, JournalError> {
        let content = NamespaceEvidence {
            namespace,
            reads: reads.clone(),
            qualification: qualification.clone(),
        };
        let encoded = encode_evidence_unbounded(std::slice::from_ref(&content))?;
        Ok(Self {
            address: encoded.root().address(),
            digest: namespace_evidence_digest(&content).map_err(DerivedError::from)?,
        })
    }

    /// Root address of the chunked evidence.
    pub(crate) const fn address(self) -> EvidenceAddress {
        self.address
    }

    /// Codec-independent content digest of the evidence.
    pub(crate) const fn digest(self) -> EvidenceDigest {
        self.digest
    }
}
