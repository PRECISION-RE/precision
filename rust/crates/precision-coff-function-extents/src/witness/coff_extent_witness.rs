use object::SectionIndex;
use precision_binary_model::InputIdentity;

use super::{CoffObjectOrigin, CoffWitnessRelation};

/// Identity of the original object an extent was derived from, beside its section and its relations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoffExtentWitness {
    /// SHA-256 identity of the complete original object bytes.
    pub object: InputIdentity,
    /// Where the object was found: as a standalone file, or as the archive member at its ordinal.
    pub origin: CoffObjectOrigin,
    /// Original one-based section that holds the declared extent.
    pub section: SectionIndex,
    /// Relations of the walks that derived the body, each with the offsets it names.
    pub relations: Vec<CoffWitnessRelation>,
}

impl CoffExtentWitness {
    /// Whether a cross-root entry or a call relation bounds the body, which then depends on another extent.
    #[must_use]
    pub fn dependent(&self) -> bool {
        self.relations.iter().any(|relation| {
            matches!(
                relation,
                CoffWitnessRelation::CrossRootEntry { .. } | CoffWitnessRelation::Call { .. }
            )
        })
    }
}
