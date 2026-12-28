use precision_pass_host::PassContext;
use precision_resource_bounds::ResourceRunOwner;

use super::{NativeAnalysisInput, PreparedAnalysis};
use crate::ProducerCapability;

/// Output accepted by the Journal's fixed native pass.
///
/// Holds its actual source, load and producer account through publication.
#[derive(Debug)]
pub struct AcceptedNativeAnalysis<'a> {
    pub(super) prepared: PreparedAnalysis,
    pub(super) input: NativeAnalysisInput<'a>,
    pub(super) capability: Option<&'a ProducerCapability>,
    pub(super) producer: ResourceRunOwner,
    pub(super) enclosing: PassContext,
}
