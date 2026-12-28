//! Named resource bounds, their defaults, and the typed error raised when one is reached.

#![forbid(unsafe_code)]

mod admission;
mod bound;
mod configuration;

pub use admission::{
    BoundDeclarations, BoundRole, DelegatedMemory, DetachedMemoryAdoptionError,
    DetachedMemoryReservation, DiagnosticContinuation, DiagnosticReservations,
    DiagnosticRetentionError, IdentityBoundRefusal, IdentityBounds, ItemBoundError,
    LiveMemoryReservation, MemoryDetachError, MemoryReservation, PendingDiagnosticRetention,
    PreparedDiagnosticRetention, ProducerMemoryBindingError, ResourceAdmission, ResourceLimit,
    ResourceReservation, ResourceRun, ResourceRunError, ResourceRunOwner, ResourceUsage,
    RootResourceScope, RootResourceScopeError, RunAttestation, ScopedMemory,
    ScopedMemoryRegistration, arc_allocation_requested_bytes,
};
pub use bound::{BoundUnit, ResourceBound, ResourceBoundError, ResourceBoundMetadata};
pub use configuration::{ResourceBounds, ResponseSizeAdvisory, constants};
pub use strum::{EnumCount, IntoEnumIterator};

pub use admission::RunAttestationMemberError;

pub use admission::{ResourceText, ResourceTextError};
