use precision_abi::{CallingConventionNameKind, ParameterIndex, ReturnIndex, ScopedValueStorage};
use precision_binary_model::ByteCount;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::scoped_text::ScopedText;

/// Admitted fields of a single convention assertion.
pub(super) enum ScopedConventionValue<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Label(ScopedText<'memory, 'resources, A, CallingConventionNameKind>),
    ParameterLocation {
        index: ParameterIndex,
        storage: ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>,
    },
    ReturnLocation {
        index: ReturnIndex,
        storage: ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>,
    },
    StackCleanup(ByteCount),
}
