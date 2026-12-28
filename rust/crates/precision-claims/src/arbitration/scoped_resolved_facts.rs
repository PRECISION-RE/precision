use std::ops::Range;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::assessed_claims::AssessedClaims;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_resolved_fact::ScopedResolvedFact;
use super::typing::ScopedTypeGraph;
use super::unique_claims::UniqueClaims;
use crate::{Claim, Element, FactKey, Policy};

/// Ordered effective fact owners and their original assessment and type graph.
pub struct ScopedResolvedFacts<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    facts: Vec<ScopedResolvedFact<'claims, 'memory, 'resources, A>>,
    _graph: ScopedTypeGraph<'claims, 'memory, 'resources, A>,
    _assessed: AssessedClaims<'claims, 'memory, 'resources, A>,
    _unused_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedResolvedFacts<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedResolvedFacts")
            .field("facts", &self.facts)
            .finish_non_exhaustive()
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedResolvedFacts<'claims, 'memory, 'resources, A>
{
    /// Resolves each fact while retaining its original source and workspace.
    ///
    /// # Errors
    /// Original admission, checkpoint, or allocator refusal.
    pub fn collect<E>(
        claims: &'claims [Claim],
        policy: &Policy,
        analysed: &[InputIdentity],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame_bytes = size_of::<Self>()
            - size_of::<AssessedClaims<'claims, 'memory, 'resources, A>>()
            - size_of::<ScopedTypeGraph<'claims, 'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let unique = UniqueClaims::collect(claims, memory, checkpoint)?;
        let assessed = AssessedClaims::collect(unique, policy, analysed, checkpoint)?;
        let graph = ScopedTypeGraph::collect(&assessed, analysed, checkpoint)?;
        let mut cursor = 0;
        let mut count = 0;
        while let Some((_, group)) = assessed.next_group(&mut cursor, checkpoint)? {
            count = super::checked_entry_count::checked_increment(count, memory)?;
            drop(group);
        }
        let slot_size = size_of::<ScopedResolvedFact<'claims, 'memory, 'resources, A>>() as u64;
        let bytes = memory
            .checked_product(count as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut unused_slots = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut facts = Vec::new();
        facts
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        cursor = 0;
        while let Some((_, group)) = assessed.next_group(&mut cursor, checkpoint)? {
            if facts.len() == count {
                let actual = super::checked_entry_count::checked_increment(count, memory)?;
                return Err(ResolutionAdmissionError::FactReplay {
                    expected: count,
                    actual,
                });
            }
            facts.push(ScopedResolvedFact::resolve(
                &group, analysed, &graph, checkpoint,
            )?);
            if !unused_slots.shrink(slot_size) {
                return Err(ResolutionAdmissionError::FactSlotAccounting);
            }
        }
        if facts.len() != count {
            return Err(ResolutionAdmissionError::FactReplay {
                expected: count,
                actual: facts.len(),
            });
        }
        Ok(Self {
            facts,
            _graph: graph,
            _assessed: assessed,
            _unused_slots: unused_slots,
            _frame: frame,
        })
    }

    /// Effective facts in semantic key order.
    #[must_use]
    pub fn facts(&self) -> &[ScopedResolvedFact<'claims, 'memory, 'resources, A>] {
        &self.facts
    }

    /// Effective facts whose elements lie in the given half-open interval.
    ///
    /// # Errors
    ///
    /// The first checkpoint refusal during the two searches.
    #[expect(
        clippy::indexing_slicing,
        reason = "the second search starts at the first bound and ends within the facts"
    )]
    pub fn elements_in_range<E>(
        &self,
        elements: Range<Element>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<&[ScopedResolvedFact<'claims, 'memory, 'resources, A>], E> {
        let start = self.first_element_at_or_after(0, elements.start, checkpoint)?;
        let end = self.first_element_at_or_after(start, elements.end, checkpoint)?;
        Ok(&self.facts[start..end])
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "the middle of a search lies below the length of what it searches"
    )]
    fn first_element_at_or_after<E>(
        &self,
        mut start: usize,
        element: Element,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<usize, E> {
        let mut end = self.facts.len();
        while start < end {
            checkpoint()?;
            let middle = start + (end - start) / 2;
            if self.facts[middle].fact().element() < element {
                start = middle + 1;
            } else {
                end = middle;
            }
        }
        Ok(start)
    }

    /// Finds a fact under the original checkpoint.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    #[expect(
        clippy::indexing_slicing,
        reason = "the middle of a search lies below the length of what it searches"
    )]
    pub fn fact<E>(
        &self,
        fact: &FactKey,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<&ScopedResolvedFact<'claims, 'memory, 'resources, A>>, E> {
        let mut start = 0;
        let mut end = self.facts.len();
        while start < end {
            checkpoint()?;
            let middle = start + (end - start) / 2;
            match self.facts[middle].fact().cmp(fact) {
                std::cmp::Ordering::Less => start = middle + 1,
                std::cmp::Ordering::Greater => end = middle,
                std::cmp::Ordering::Equal => return Ok(Some(&self.facts[middle])),
            }
        }
        Ok(None)
    }
}
