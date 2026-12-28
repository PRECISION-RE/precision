use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::{NamespaceId, NativeQualification, ReadCertificate};

/// Content a human review examined for one semantic namespace: its reads and its full qualification.
///
/// The realisation that produced it and the view it was read at are not part of the content, so an equal
/// content keeps its identity across rebuilds and republications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = NamespaceEvidenceView)]
#[wire_source(error = NamespaceEvidenceSourceError, constructed, buffered_error = NamespaceEvidenceBufferedSourceError)]
pub struct NamespaceEvidence {
    /// Semantic identity of the namespace the evidence was examined under.
    pub namespace: NamespaceId,
    /// Complete semantic read certificate of the namespace.
    pub reads: ReadCertificate,
    /// Complete qualification of the namespace, refusals included.
    pub qualification: NativeQualification,
}
