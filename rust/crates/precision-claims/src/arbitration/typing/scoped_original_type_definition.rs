use precision_resource_bounds::ResourceAdmission;

use super::super::scoped_fixed_fact::ScopedFixedFact;
use crate::FactKey;

/// Original shape or width contest and its admitted support.
pub(in crate::arbitration) enum ScopedOriginalTypeDefinition<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    Shape {
        fact: FactKey,
        value: ScopedFixedFact<'claims, 'memory, 'resources, A, precision_types::TypeShape>,
    },
    Size {
        fact: FactKey,
        value: ScopedFixedFact<'claims, 'memory, 'resources, A, precision_binary_model::BitCount>,
    },
}

impl<A: ResourceAdmission + ?Sized> ScopedOriginalTypeDefinition<'_, '_, '_, A> {
    /// Transfers only inline residency to an admitted containing allocation.
    pub(super) fn retire_inline_frames(&mut self) {
        match self {
            Self::Shape { value, .. } => value.retire_inline_frames(),
            Self::Size { value, .. } => value.retire_inline_frames(),
        }
    }
}
