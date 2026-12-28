use std::{error::Error, marker::PhantomData};

use precision_bounded_text::{BoundedTextSourceError, TextKind};
use precision_resource_bounds::{IdentityBounds, MemoryReservation, ResourceAdmission};
use precision_wire_model::SourceModel;

use super::nested::Projected;
use super::{CanonicalStoredMembers, SourceDocument, StoredObjectModel};

/// Validates one member while the enclosing model's verdict is still pending.
///
/// The nested object can use that empty verdict's storage for one selection.
#[derive(Debug)]
pub struct StoredMemberValidation<
    'call,
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    const N: usize,
> {
    pub(super) members: &'call CanonicalStoredMembers<'row, 'source, 'workspace, 'resources, A, N>,
    pub(super) frame: &'call mut MemoryReservation<'workspace, 'resources, A>,
    pub(super) index: usize,
    pub(super) domain: PhantomData<fn() -> Domain>,
}

/// Validates the last declared member with the ordinary original positions.
#[derive(Debug)]
pub struct StoredLastMemberValidation<
    'call,
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    const N: usize,
> {
    pub(super) members: &'call CanonicalStoredMembers<'row, 'source, 'workspace, 'resources, A, N>,
    pub(super) frame: &'call mut MemoryReservation<'workspace, 'resources, A>,
    pub(super) domain: PhantomData<fn() -> Domain>,
}

impl<A, Domain, const N: usize> StoredLastMemberValidation<'_, '_, '_, '_, '_, A, Domain, N>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    /// Validates the original last object under its enclosing admitted reply.
    ///
    /// # Errors
    /// Original source, model or replay refusal.
    pub fn validate_object<Root: StoredObjectModel<M>, const M: usize>(
        self,
    ) -> Projected<A::Error, Root::Error> {
        let reply_bytes = size_of::<Projected<A::Error, Domain>>();
        // The last ordinal is materialized in the original result's vacant
        // space. The locator either consumes it or leaves the reply vacant
        // before selecting the typed fallback. No ordinal crosses delivery.
        debug_assert!(std::ptr::eq(self.members.memory(), self.frame.workspace()));
        debug_assert!(reply_bytes >= size_of::<usize>());
        self.members
            .validate_object_with_reply::<Root, M>(|| N - 1, reply_bytes, self.frame)
    }
}

/// The original last member after its enclosing selection view has retired.
#[derive(Debug)]
pub struct StoredTerminalMemberValidation<
    'call,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
> {
    pub(super) document: &'call SourceDocument<'source, 'workspace, 'resources, A>,
    pub(super) frame: &'call mut MemoryReservation<'workspace, 'resources, A>,
    pub(super) span: (u16, u16),
    pub(super) first_literal_end: Option<std::num::NonZeroU16>,
    pub(super) retired: u64,
    pub(super) reply_bytes: usize,
    pub(super) domain: PhantomData<fn() -> Domain>,
}

impl<A, Domain> StoredTerminalMemberValidation<'_, '_, '_, '_, A, Domain>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    /// Validates the observed original object under the enclosing typed reply.
    ///
    /// # Errors
    /// The original source, model or scratch refusal.
    pub fn validate_object<Root: StoredObjectModel<M>, const M: usize>(
        self,
    ) -> Projected<A::Error, Root::Error> {
        super::nested::validate_observed_terminal_members::<A, Root, M>(
            self.document,
            (self.span, self.first_literal_end, self.retired),
            self.reply_bytes,
            self.frame,
        )
    }
}

impl<'call, 'row, 'source, 'workspace, 'resources, A, Domain, const N: usize>
    StoredMemberValidation<'call, 'row, 'source, 'workspace, 'resources, A, Domain, N>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    pub(super) const fn workspace_bytes() -> usize {
        size_of::<Self>() + size_of::<&mut Self>()
    }

    /// Position of the member in its enclosing declaration.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Original member view for ordinary validation.
    #[must_use]
    pub const fn members(
        &self,
    ) -> &'call CanonicalStoredMembers<'row, 'source, 'workspace, 'resources, A, N> {
        self.members
    }

    /// Validates a nested object without an emission sink.
    ///
    /// # Errors
    /// Original source, model, or replay refusal.
    pub fn validate_object<Root: StoredObjectModel<M>, const M: usize>(
        &mut self,
    ) -> Projected<A::Error, Root::Error> {
        let reply_bytes = size_of::<Projected<A::Error, Domain>>();
        let index = self.index;
        self.members
            .validate_object_with_reply::<Root, M>(move || index, reply_bytes, self.frame)
    }

    /// Validates the original bounded text using this member's admitted reply.
    ///
    /// # Errors
    /// Original source or declared text-model refusal.
    pub fn validate_bounded_text<K: TextKind>(
        &mut self,
    ) -> Projected<A::Error, BoundedTextSourceError> {
        let reply_bytes = size_of::<Projected<A::Error, Domain>>();
        self.members
            .validate_bounded_text_with_reply::<K>(self.index, reply_bytes, self.frame)
    }

    /// Validates canonical identity resource limits within the pending member reply.
    ///
    /// # Errors
    /// Original source, resource-model or admission refusal.
    pub fn validate_identity_bounds(
        &mut self,
    ) -> Projected<A::Error, <IdentityBounds as SourceModel>::Error> {
        let reply_bytes = size_of::<Projected<A::Error, Domain>>();
        self.members
            .validate_identity_bounds_with_reply(self.index, reply_bytes, self.frame)
    }
}
