use precision_resource_bounds::ResourceAdmission;
use precision_types::TypeId;

use super::{ScopedDataTypeEvidenceSupports, ScopedPrototypeEvidenceSupports};

/// Referenced type pairs in retained declaration and evidence order.
pub(in crate::arbitration) trait ConstraintTypePairs {
    fn declaration_count(&self) -> usize;
    fn evidence_count(&self) -> usize;
    fn declaration_type(&self, index: usize) -> Option<TypeId>;
    fn evidence_type(&self, index: usize) -> Option<TypeId>;
}

impl<A: ResourceAdmission + ?Sized> ConstraintTypePairs
    for ScopedDataTypeEvidenceSupports<'_, '_, A>
{
    fn declaration_count(&self) -> usize {
        self.declarations().len()
    }
    fn evidence_count(&self) -> usize {
        self.evidence().len()
    }
    fn declaration_type(&self, index: usize) -> Option<TypeId> {
        self.declarations()
            .get(index)?
            .assertion()
            .borrowed()
            .referenced_type()
    }
    fn evidence_type(&self, index: usize) -> Option<TypeId> {
        self.evidence()
            .get(index)?
            .assertion()
            .borrowed()
            .referenced_type()
    }
}

impl<A: ResourceAdmission + ?Sized> ConstraintTypePairs
    for ScopedPrototypeEvidenceSupports<'_, '_, A>
{
    fn declaration_count(&self) -> usize {
        self.declarations().len()
    }
    fn evidence_count(&self) -> usize {
        self.evidence().len()
    }
    fn declaration_type(&self, index: usize) -> Option<TypeId> {
        self.declarations().get(index)?.value().referenced_type()
    }
    fn evidence_type(&self, index: usize) -> Option<TypeId> {
        self.evidence().get(index)?.value().referenced_type()
    }
}
