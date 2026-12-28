use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::{NamespaceId, NativeReference, ReadCertificate};

/// Original producer scope and actual witnesses retained by a human review.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = ExaminedNamespaceView)]
#[wire_source(error = ExaminedNamespaceSourceError, constructed, borrowed, buffered_error = ExaminedNamespaceBufferedSourceError)]
pub struct ExaminedNamespace {
    /// Semantic namespace identity.
    pub namespace: NamespaceId,
    /// Actual original execution view retained with the qualified scope.
    pub read_revision: precision_journal_model::AnalysisRevision,
    /// Complete original semantic read certificate.
    pub reads: ReadCertificate,
    /// Actual positively qualified instruction witnesses.
    pub references: Vec<NativeReference>,
}
