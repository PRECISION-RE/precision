use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::resolution_admission_error::ResolutionAdmissionError;
use crate::{Claim, ClaimStatus};

/// Distinct claims ordered by identifier while their backing storage remains admitted.
pub(super) struct UniqueClaims<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    entries: Vec<(&'claims Claim, ClaimStatus)>,
    memory: &'memory ScopedMemory<'resources, A>,
    reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    UniqueClaims<'claims, 'memory, 'resources, A>
{
    /// Collects the first claim of each identity with the greatest observed status.
    #[expect(
        clippy::indexing_slicing,
        reason = "the distinct prefix never passes the entry being read"
    )]
    pub(super) fn collect<E>(
        claims: &'claims [Claim],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = memory
            .checked_product(
                claims.len() as u64,
                size_of::<(&Claim, ClaimStatus)>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut entries: Vec<(&Claim, ClaimStatus)> = Vec::new();
        entries
            .try_reserve_exact(claims.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for claim in claims {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            entries.push((claim, claim.status()));
        }
        sort_entries(
            &mut entries,
            &mut reservation,
            memory,
            checkpoint,
            |left, right| left.id().cmp(&right.id()),
        )?;
        let mut distinct = 0usize;
        for index in 0..entries.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if distinct > 0 && entries[distinct - 1].0.id() == entries[index].0.id() {
                entries[distinct - 1].1 = entries[distinct - 1].1.max(entries[index].1);
            } else {
                entries.swap(distinct, index);
                distinct += 1;
            }
        }
        entries.truncate(distinct);
        memory
            .admit_entries(distinct as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        Ok(Self {
            entries,
            memory,
            reservation,
            _frame: frame,
        })
    }

    /// Claims in the same semantic order as the arbitration map.
    pub(super) fn entries(&self) -> &[(&'claims Claim, ClaimStatus)] {
        &self.entries
    }

    /// The same original admission used for the retained ordered claims.
    pub(super) fn memory(&self) -> &'memory ScopedMemory<'resources, A> {
        self.memory
    }

    /// Groups facts while preserving the existing identifier order within each fact.
    pub(super) fn order_by_fact<E>(
        mut self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        sort_entries(
            &mut self.entries,
            &mut self.reservation,
            self.memory,
            checkpoint,
            |left, right| left.content().fact().cmp(&right.content().fact()),
        )?;
        Ok(self)
    }
}

/// Stable ordering over fixed-width claim keys with an admitted replacement buffer.
#[expect(
    clippy::indexing_slicing,
    reason = "both cursors stay within their run of the entries"
)]
fn sort_entries<'claims, 'memory, 'resources, A, E>(
    entries: &mut Vec<(&'claims Claim, ClaimStatus)>,
    reservation: &mut MemoryReservation<'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
    compare: impl Fn(&Claim, &Claim) -> std::cmp::Ordering,
) -> Result<(), ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let scratch_frame_bytes = size_of::<Vec<(&Claim, ClaimStatus)>>()
        + size_of::<[MemoryReservation<'memory, 'resources, A>; 2]>()
        + size_of::<[usize; 6]>()
        + size_of::<u64>()
        + size_of_val(&compare);
    let _scratch_frame = memory
        .reserve(scratch_frame_bytes as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let bytes = memory
        .checked_product(
            entries.len() as u64,
            size_of::<(&Claim, ClaimStatus)>() as u64,
        )
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut scratch_reservation = memory
        .reserve(bytes)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut scratch = Vec::new();
    scratch
        .try_reserve_exact(entries.len())
        .map_err(ResolutionAdmissionError::Allocation)?;
    let mut width = 1usize;
    while width < entries.len() {
        scratch.clear();
        let mut start = 0usize;
        while start < entries.len() {
            let middle = start.saturating_add(width).min(entries.len());
            let end = middle.saturating_add(width).min(entries.len());
            let mut left = start;
            let mut right = middle;
            while left < middle || right < end {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if right == end
                    || (left < middle && !compare(entries[left].0, entries[right].0).is_gt())
                {
                    scratch.push(entries[left]);
                    left += 1;
                } else {
                    scratch.push(entries[right]);
                    right += 1;
                }
            }
            start = end;
        }
        std::mem::swap(entries, &mut scratch);
        std::mem::swap(reservation, &mut scratch_reservation);
        width = width.saturating_mul(2);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod wire_test_support {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/wire_support/mod.rs"
        ));
    }

    use std::cell::Cell;
    use std::collections::BTreeMap;

    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
    use precision_resource_bounds::{
        ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    use super::{ResolutionAdmissionError, UniqueClaims};
    use crate::{
        Claim, ClaimContent, CommentText, Element, EvidenceClass, FactValue, Producer,
        ProducerName, ProducerVersion, SourceClass,
    };

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    /// Each observed checkpoint must return the original stop and release just the interrupted operation.
    fn assert_stops<A: ResourceAdmission + ?Sized, T>(
        memory: &ScopedMemory<'_, A>,
        baseline: u64,
        checks: usize,
        mut run: impl FnMut(
            &mut dyn FnMut() -> Result<(), Stop>,
        ) -> Result<T, ResolutionAdmissionError<Stop>>,
    ) {
        assert!(checks > 0);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = run(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(reached, stop_at);
            assert_eq!(memory.retained_bytes(), baseline);
        }
    }

    struct Admission {
        memory_limit: Cell<u64>,
        peak: Cell<u64>,
        bounds: ResourceBounds,
    }

    impl ResourceAdmission for Admission {
        type Error = ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }

        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            if bound == ResourceBound::PassMemory {
                self.peak.set(self.peak.get().max(attempted));
                bound.check(self.memory_limit.get(), attempted)
            } else {
                self.bounds.check(bound, attempted)
            }
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            if bound == ResourceBound::PassMemory {
                let total = bound.checked_total(self.memory_limit.get(), current, additional)?;
                self.peak.set(self.peak.get().max(total));
                Ok(total)
            } else {
                self.bounds.checked_total(bound, current, additional)
            }
        }
    }

    fn contest_pairs<'a>(
        contest: &super::super::checked_value_contest::CheckedValueContest<
            'a,
            '_,
            '_,
            ResourceBounds,
            crate::SymbolName,
        >,
    ) -> Vec<(&'a crate::SymbolName, crate::ClaimId)> {
        let mut pairs = Vec::new();
        let mut cursor = 0;
        while let Some(proposal) = contest
            .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
            .unwrap()
        {
            pairs.push((proposal.value, proposal.claim));
        }
        pairs
    }

    fn claim(address: u64) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("test").unwrap())
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ))
            .value(FactValue::Comment {
                text: CommentText::new("value").unwrap(),
            })
            .source(SourceClass::DebugInformation)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    #[test]
    fn claim_ordering_admits_its_complete_scratch_and_releases_it_on_stop_and_unwind() {
        use precision_resource_bounds::MemoryReservation;
        let claims = [claim(2), claim(1)];
        let slot_bytes = size_of::<(&Claim, crate::ClaimStatus)>() as u64;
        let backing_bytes = slot_bytes * claims.len() as u64;
        let sibling_bytes = size_of::<u64>() as u64;
        let frame_bytes = (size_of::<Vec<(&Claim, crate::ClaimStatus)>>()
            + size_of::<[MemoryReservation<'_, '_, ResourceBounds>; 2]>()
            + size_of::<[usize; 6]>()
            + size_of::<u64>()) as u64;
        let required = sibling_bytes + backing_bytes + frame_bytes + backing_bytes;
        for limit in [required - 1, required, required + 1] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(sibling_bytes).unwrap();
            let mut backing = memory.reserve(backing_bytes).unwrap();
            let mut entries = claims.iter().map(|claim| (claim, claim.status())).collect();
            let result = super::sort_entries(
                &mut entries,
                &mut backing,
                &memory,
                &mut || Ok::<_, Stop>(()),
                |left, right| left.id().cmp(&right.id()),
            );
            if limit < required {
                assert!(
                    matches!(result, Err(ResolutionAdmissionError::Stopped(Stop::Resource(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
                }))) if actual_limit == limit && attempted == required)
                );
            } else {
                result.unwrap();
                assert!(
                    entries
                        .windows(2)
                        .all(|pair| pair[0].0.id() <= pair[1].0.id())
                );
            }
            assert_eq!(memory.retained_bytes(), sibling_bytes + backing_bytes);
            drop(backing);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let mut backing = memory.reserve(backing_bytes).unwrap();
        let mut entries = claims.iter().map(|claim| (claim, claim.status())).collect();
        let mut reached = 0;
        let stopped = super::sort_entries(
            &mut entries,
            &mut backing,
            &memory,
            &mut || {
                reached += 1;
                if reached == 2 {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            },
            |left, right| left.id().cmp(&right.id()),
        );
        assert!(matches!(
            stopped,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = super::sort_entries(
                &mut entries,
                &mut backing,
                &memory,
                &mut || Ok::<_, Stop>(()),
                |_, _| panic!("comparison unwind"),
            );
        }));
        assert!(unwind.is_err());
        assert_eq!(memory.retained_bytes(), sibling_bytes + backing_bytes);
        drop(backing);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn human_name(name: &str, predecessor: Option<crate::ClaimId>) -> Claim {
        name_claim(name, SourceClass::HumanDecision, predecessor)
    }

    fn name_claim(name: &str, source: SourceClass, predecessor: Option<crate::ClaimId>) -> Claim {
        name_claim_with_role(name, source, predecessor, crate::NameRole::Primary)
    }

    fn name_claim_with_role(
        name: &str,
        source: SourceClass,
        predecessor: Option<crate::ClaimId>,
        role: crate::NameRole,
    ) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(name).unwrap())
            .build();
        let decision = predecessor.map(|identity| {
            crate::ClaimDecision::builder()
                .conflict("11".repeat(32).parse().unwrap())
                .predecessors(vec![identity])
                .build()
                .unwrap()
        });
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::Name {
                name: crate::SymbolName::new(name).unwrap(),
                role,
            })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .maybe_decision(decision)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn return_claim(source: SourceClass, behavior: crate::ReturnBehavior) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("test").unwrap())
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::NoReturn { behavior })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn switch_claim(source: SourceClass, encoding: crate::SwitchEntryEncoding) -> Claim {
        use precision_binary_model::{ByteCount, StageRange};
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("test").unwrap())
            .build();
        let table =
            StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0x2000)), 8).unwrap();
        let layout = crate::SwitchLayout::builder()
            .storage(table)
            .entry_size(ByteCount::new(4))
            .encoding(encoding)
            .build()
            .unwrap();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
            ))
            .value(FactValue::SwitchLayout { layout })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn boundary_claim(last: u64) -> Claim {
        use precision_binary_model::StageRange;
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("test").unwrap())
            .build();
        let mut ranges = Vec::new();
        for index in 0..16 {
            let start = StageAddress::RuntimeImage(VirtualAddress::new(0x1000 + index * 32));
            ranges.push(StageRange::new(start, 16).unwrap());
        }
        ranges.push(
            StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(last)), 16).unwrap(),
        );
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
            ))
            .value(FactValue::FunctionBoundaries {
                body: crate::FunctionBody::new(ranges).unwrap(),
            })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn target_claim(targets: &[u64], author: &str, switch: bool) -> Claim {
        target_claim_with(
            targets,
            author,
            switch,
            SourceClass::HumanDecision,
            crate::SetExtent::Closed,
        )
    }

    fn target_claim_with(
        targets: &[u64],
        author: &str,
        switch: bool,
        source: SourceClass,
        extent: crate::SetExtent,
    ) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        let targets = crate::SetAssertion::builder()
            .members(
                targets
                    .iter()
                    .map(|target| StageAddress::RuntimeImage(VirtualAddress::new(*target)))
                    .collect(),
            )
            .extent(extent)
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(if switch {
                FactValue::SwitchTargets { targets }
            } else {
                FactValue::CallTargets { targets }
            })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn comment_claim(text: &str, source: SourceClass, author: &str) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::Comment {
                text: CommentText::new(text).unwrap(),
            })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn reference_claim(membership: crate::Membership, author: &str) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        let reference = crate::CrossReference::builder()
            .target(StageAddress::RuntimeImage(VirtualAddress::new(7)))
            .kind(crate::CrossReferenceKind::Data)
            .build();
        let assertion = crate::ReferenceAssertion::builder()
            .reference(reference)
            .membership(membership)
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::CrossReferences { assertion })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn return_prototype_claim(
        type_id: precision_types::TypeId,
        source: SourceClass,
        author: &str,
    ) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        Claim::new(
            ClaimContent::builder()
                .bounds(&ResourceBounds::default())
                .element(Element::new(
                    InputIdentity::of_content(b"image"),
                    StageAddress::RuntimeImage(VirtualAddress::new(1)),
                ))
                .value(FactValue::Prototype {
                    assertion: crate::PrototypeAssertion::ReturnType {
                        index: precision_abi::ReturnIndex::new(0),
                        type_id,
                    },
                })
                .source(source)
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("test").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .attribution(TrackingLevel::Complete.project(&record))
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        )
    }

    fn prototype_count_claim(count: u64, author: &str) -> Claim {
        prototype_count_claim_with_source(count, SourceClass::HumanDecision, author)
    }

    fn prototype_count_claim_with_source(count: u64, source: SourceClass, author: &str) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .value(FactValue::Prototype {
                assertion: crate::PrototypeAssertion::ParameterCount {
                    count: precision_binary_model::ElementCount::new(count),
                },
            })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn prototype_type_claim(
        type_id: precision_types::TypeId,
        source: SourceClass,
        author: &str,
    ) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        Claim::new(
            ClaimContent::builder()
                .bounds(&ResourceBounds::default())
                .element(Element::new(
                    InputIdentity::of_content(b"image"),
                    StageAddress::RuntimeImage(VirtualAddress::new(1)),
                ))
                .value(FactValue::Prototype {
                    assertion: crate::PrototypeAssertion::Type { type_id },
                })
                .source(source)
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("test").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .attribution(TrackingLevel::Complete.project(&record))
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        )
    }

    fn type_definition_claim(
        assertion: crate::DataTypeAssertion,
        source: SourceClass,
        author: &str,
    ) -> Claim {
        type_definition_claim_for(
            precision_types::TypeId::from_digest([1; 32]),
            assertion,
            source,
            author,
        )
    }

    fn type_definition_claim_for(
        type_id: precision_types::TypeId,
        assertion: crate::DataTypeAssertion,
        source: SourceClass,
        author: &str,
    ) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        let content = ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::Type { type_id })
            .value(FactValue::DataType { assertion })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        Claim::new(content)
    }

    fn contested_field_names() -> [Claim; 2] {
        use precision_types::{FieldIndex, FieldName};

        [
            type_definition_claim(
                crate::DataTypeAssertion::FieldName {
                    index: FieldIndex::new(0),
                    name: FieldName::new("zeta").unwrap(),
                },
                SourceClass::HumanDecision,
                "first",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::FieldName {
                    index: FieldIndex::new(0),
                    name: FieldName::new("alpha").unwrap(),
                },
                SourceClass::HumanDecision,
                "second",
            ),
        ]
    }

    #[test]
    fn checked_data_type_contest_preserves_variable_name_order_and_stops() {
        use super::super::{
            assessed_claims::AssessedClaims, scalar_resolution::ScalarResolution,
            scalar_value::ScalarValue, value_claims::ValueClaims,
        };
        let claims = contested_field_names();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (fact, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = ScalarResolution::decide(
            fact,
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::DataType { assertion } => Some(assertion),
                _ => None,
            }),
            None,
        );
        let ScalarValue::Unresolved { candidates } = &expected.value else {
            panic!("expected tied field names");
        };
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .data_type_contest(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        let mut cursor = 0;
        for candidate in candidates {
            let proposal = actual
                .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            assert_eq!(proposal.value, candidate.value());
        }
        assert!(
            actual
                .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .is_none()
        );
        drop(actual);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            group.data_type_contest(&mut checkpoint)
        });
        let mut scalar_checks = 0;
        let scalar = group
            .original_data_type_scalar(&mut || {
                scalar_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&scalar, &serde_json::to_value(&expected.value).unwrap());
        let super::super::scoped_scalar_value::ScopedScalarValue::Unresolved(supports) =
            scalar.value()
        else {
            panic!("expected retained type ties");
        };
        assert_eq!(supports.len(), candidates.len());
        for (support, candidate) in supports.iter().zip(candidates) {
            assert_eq!(support.claims(), candidate.claims());
            assert_eq!(
                support
                    .assertion()
                    .borrowed()
                    .compare_checked(candidate.value().into(), &mut || Ok::<_, Stop>(()))
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
        }
        drop(scalar);
        assert_stops(&memory, baseline, scalar_checks, |mut checkpoint| {
            group.original_data_type_scalar(&mut checkpoint)
        });
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn checked_convention_contest_preserves_label_order_and_stops() {
        use super::super::{
            assessed_claims::AssessedClaims, scalar_resolution::ScalarResolution,
            scalar_value::ScalarValue, value_claims::ValueClaims,
        };
        let claim = |label: &str, author: &str| {
            let record = AttributionRecord::builder()
                .client(ClientName::new("test").unwrap())
                .author(AuthorName::new(author).unwrap())
                .build();
            Claim::new(
                ClaimContent::builder()
                    .bounds(&ResourceBounds::default())
                    .element(Element::new(
                        InputIdentity::of_content(b"image"),
                        StageAddress::RuntimeImage(VirtualAddress::new(1)),
                    ))
                    .value(FactValue::CallingConvention {
                        assertion: crate::ConventionAssertion::Label {
                            name: precision_abi::CallingConventionName::new(label).unwrap(),
                        },
                    })
                    .source(SourceClass::HumanDecision)
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("test").unwrap())
                            .version(ProducerVersion::new("1.0.0").unwrap())
                            .build(),
                    )
                    .attribution(TrackingLevel::Complete.project(&record))
                    .evidence(EvidenceClass::Exact)
                    .build()
                    .unwrap(),
            )
        };
        let claims = [claim("stdcall", "first"), claim("cdecl", "second")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (fact, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = ScalarResolution::decide(
            fact,
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::CallingConvention { assertion } => Some(assertion),
                _ => None,
            }),
            None,
        );
        let ScalarValue::Unresolved { candidates } = &expected.value else {
            panic!("expected tied convention labels");
        };
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .convention_contest(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        let mut cursor = 0;
        for candidate in candidates {
            let proposal = actual
                .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            assert_eq!(proposal.value, candidate.value());
        }
        assert!(
            actual
                .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .is_none()
        );
        let mut scalar_checks = 0;
        let scalar = super::super::scoped_convention_scalar::ScopedConventionScalar::from_contest(
            actual,
            &mut || {
                scalar_checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        let super::super::scoped_convention_scalar_value::ScopedConventionScalarValue::Unresolved(
            actual,
        ) = scalar.value()
        else {
            panic!("expected retained convention ties");
        };
        assert_eq!(actual.len(), candidates.len());
        for (actual, expected) in actual.iter().zip(candidates) {
            assert_eq!(actual.claims(), expected.claims());
            assert_eq!(
                actual
                    .assertion()
                    .borrowed()
                    .compare_checked(
                        crate::value::ConventionAssertionBorrowed::from(expected.value()),
                        &mut || Ok::<_, Stop>(())
                    )
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
        }
        drop(scalar);
        for stop_at in 1..=scalar_checks {
            let contest = group.convention_contest(&mut || Ok::<_, Stop>(())).unwrap();
            let mut reached = 0;
            let stopped =
                super::super::scoped_convention_scalar::ScopedConventionScalar::from_contest(
                    contest,
                    &mut || {
                        reached += 1;
                        if reached == stop_at {
                            Err(Stop::Checkpoint)
                        } else {
                            Ok(())
                        }
                    },
                );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        let selection = group
            .convention_selection(&mut || Ok::<_, Stop>(()))
            .unwrap();
        wire_test_support::assert_root(
            &selection,
            &serde_json::json!({
                "kind": "calling_convention",
                "assertion": serde_json::to_value(&expected.value).unwrap(),
            }),
        );
        assert!(selection.common().is_none());
        assert_eq!(selection.conflict(), expected.conflict.as_ref());
        assert_eq!(
            selection
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        drop(selection);
        assert_eq!(memory.retained_bytes(), baseline);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.convention_contest(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn convention_ties_retain_common_storage_and_original_stop() {
        use super::super::assessed_claims::AssessedClaims;
        use precision_abi::{
            ParameterIndex, StackLocation, StorageLocation, StoragePiece, ValueStorage,
        };
        use precision_binary_model::{BitCount, ByteDisplacement};
        let storage = |value_offset, stack_offset, width| {
            ValueStorage::builder()
                .size(BitCount::new(64))
                .pieces(vec![
                    StoragePiece::builder()
                        .value_offset(BitCount::new(value_offset))
                        .location(StorageLocation::Stack {
                            location: StackLocation::builder()
                                .offset(ByteDisplacement::new(stack_offset))
                                .size(BitCount::new(width))
                                .build()
                                .unwrap(),
                        })
                        .build(),
                ])
                .build()
                .unwrap()
        };
        let whole = storage(0, 0, 64);
        let partial = storage(16, 2, 16);
        let claim = |storage: ValueStorage, author: &str| {
            let record = AttributionRecord::builder()
                .client(ClientName::new("test").unwrap())
                .author(AuthorName::new(author).unwrap())
                .build();
            Claim::new(
                ClaimContent::builder()
                    .bounds(&ResourceBounds::default())
                    .element(Element::new(
                        InputIdentity::of_content(b"image"),
                        StageAddress::RuntimeImage(VirtualAddress::new(1)),
                    ))
                    .value(FactValue::CallingConvention {
                        assertion: crate::ConventionAssertion::ParameterLocation {
                            index: ParameterIndex::new(0),
                            storage,
                        },
                    })
                    .source(SourceClass::HumanDecision)
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("test").unwrap())
                            .version(ProducerVersion::new("1.0.0").unwrap())
                            .build(),
                    )
                    .attribution(TrackingLevel::Complete.project(&record))
                    .evidence(EvidenceClass::Exact)
                    .build()
                    .unwrap(),
            )
        };
        let claims = [claim(whole, "first"), claim(partial.clone(), "second")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (fact, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = super::super::convention_resolver::resolve_convention(fact, group.entries());
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let selected = group
            .convention_selection(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&selected, &serde_json::to_value(&expected.value).unwrap());
        let common = selected.common().expect("overlap retains its known bits");
        assert_eq!(common.storage(), &partial);
        let mut identities = [claims[0].id(), claims[1].id()];
        identities.sort_unstable();
        assert_eq!(common.claims(), identities);
        drop(selected);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            group.convention_selection(&mut checkpoint)
        });
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    fn conflicting_cleanup_claims() -> [Claim; 2] {
        use precision_binary_model::ByteCount;
        let claim = |bytes, source: SourceClass, author: &str| {
            let record = AttributionRecord::builder()
                .client(ClientName::new("test").unwrap())
                .author(AuthorName::new(author).unwrap())
                .build();
            Claim::new(
                ClaimContent::builder()
                    .bounds(&ResourceBounds::default())
                    .element(Element::new(
                        InputIdentity::of_content(b"image"),
                        StageAddress::RuntimeImage(VirtualAddress::new(1)),
                    ))
                    .value(FactValue::CallingConvention {
                        assertion: crate::ConventionAssertion::StackCleanup {
                            bytes: ByteCount::new(bytes),
                        },
                    })
                    .source(source)
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("test").unwrap())
                            .version(ProducerVersion::new("1.0.0").unwrap())
                            .build(),
                    )
                    .attribution(TrackingLevel::Complete.project(&record))
                    .evidence(EvidenceClass::Exact)
                    .build()
                    .unwrap(),
            )
        };
        [
            claim(0, SourceClass::HumanDecision, "human"),
            claim(4, SourceClass::BinaryDerivedProof, "binary"),
        ]
    }

    #[test]
    fn convention_binary_proof_keeps_owned_evidence_and_first_stop() {
        use super::super::{
            assessed_claims::AssessedClaims, convention_resolver::resolve_convention,
        };
        let claims = conflicting_cleanup_claims();
        let admission = Admission {
            memory_limit: Cell::new(u64::MAX),
            peak: Cell::new(0),
            bounds: ResourceBounds::default(),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (fact, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = resolve_convention(fact, group.entries());
        let original = expected
            .conflicts
            .iter()
            .find(|conflict| conflict.category() == crate::ConflictCategory::ConstraintViolation)
            .unwrap();
        let crate::ConstraintViolation::CallingConventionProof { effective, proofs } =
            original.constraint().unwrap()
        else {
            panic!("expected binary proof evidence")
        };
        let baseline = memory.retained_bytes();
        admission.peak.set(0);
        let mut checks = 0;
        let selection = group
            .convention_selection(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&selection, &serde_json::to_value(&expected.value).unwrap());
        let actual = selection.proof().expect("expected retained proof");
        assert_eq!(actual.id(), original.id());
        assert_eq!(actual.fact(), original.fact());
        assert_eq!(actual.outcome(), original.outcome());
        assert_eq!(actual.claims(), original.claims());
        assert_eq!(actual.effective().len(), effective.len());
        assert_eq!(actual.proofs().len(), proofs.len());
        for (actual, expected) in actual
            .effective()
            .iter()
            .zip(effective)
            .chain(actual.proofs().iter().zip(proofs))
        {
            assert_eq!(actual.claims(), expected.claims());
            assert_eq!(
                actual
                    .assertion()
                    .borrowed()
                    .compare_checked(
                        crate::value::ConventionAssertionBorrowed::from(expected.value()),
                        &mut || Ok::<_, Stop>(())
                    )
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
        }
        let peak = admission.peak.get();
        assert!(peak > baseline);
        drop(selection);
        assert_eq!(memory.retained_bytes(), baseline);
        admission.memory_limit.set(peak - 1);
        let refused = group.convention_selection(&mut || Ok::<_, Stop>(()));
        assert!(
            matches!(refused, Err(ResolutionAdmissionError::Stopped(Stop::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
        ))) if limit == peak - 1 && attempted == peak)
        );
        assert_eq!(memory.retained_bytes(), baseline);
        admission.memory_limit.set(peak);
        let exact = group
            .convention_selection(&mut || Ok::<_, Stop>(()))
            .unwrap();
        assert_eq!(exact.proof().unwrap().id(), original.id());
        wire_test_support::assert_root(&exact, &serde_json::to_value(&expected.value).unwrap());
        drop(exact);
        admission.memory_limit.set(peak + size_of::<u64>() as u64);
        let raised = group
            .convention_selection(&mut || Ok::<_, Stop>(()))
            .unwrap();
        assert_eq!(raised.proof().unwrap().claims(), original.claims());
        drop(raised);
        assert_eq!(memory.retained_bytes(), baseline);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            group.convention_selection(&mut checkpoint)
        });
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    fn assert_graph_integer(
        memory: &ScopedMemory<'_, ResourceBounds>,
        graph: &super::super::typing::ScopedTypeGraph<'_, '_, '_, ResourceBounds>,
        id: precision_types::TypeId,
        expected: &BTreeMap<precision_types::TypeId, precision_types::TypeDefinition>,
    ) {
        let graph_baseline = memory.retained_bytes();
        let integer = precision_types::IntegerValue::from_signed_bytes_be(&[0, 128, 0, 0, 0]);
        let expected_integer = precision_types::IntegerTypeCheck::check(&integer, id, expected);
        let mut integer_checks = 0;
        let checked = graph
            .check_integer(&integer, id, &mut || {
                integer_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(checked.value(), expected_integer.value());
        assert_eq!(checked.violation(), expected_integer.violation());
        assert_eq!(checked.definitions(), expected_integer.definitions());
        drop(checked);
        assert_stops(memory, graph_baseline, integer_checks, |mut checkpoint| {
            graph.check_integer(&integer, id, &mut checkpoint)
        });
    }

    #[test]
    fn checked_type_graph_retains_effective_definition_owners() {
        use super::super::assessed_claims::AssessedClaims;
        use precision_binary_model::BitCount;
        use precision_types::{PrimitiveEncoding, TypeDefinition, TypeId, TypeShape};

        let shape = TypeShape::Primitive {
            encoding: PrimitiveEncoding::SignedInteger,
        };
        let bits = BitCount::new(32);
        let claims = [
            type_definition_claim(
                crate::DataTypeAssertion::Shape { shape },
                SourceClass::HumanDecision,
                "shape",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::Size { bits },
                SourceClass::HumanDecision,
                "size",
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let original =
            super::super::typing::ScopedOriginalTypeDefinitions::collect(&assessed, &mut || {
                Ok::<_, Stop>(())
            })
            .unwrap();
        let widths =
            super::super::typing::ScopedConstrainedWidths::collect(&assessed, &inputs, &mut || {
                Ok::<_, Stop>(())
            })
            .unwrap();
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let graph = super::super::typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || {
            checks += 1;
            Ok::<_, Stop>(())
        })
        .unwrap();
        assert_eq!(
            graph.graph(),
            [(
                TypeId::from_digest([1; 32]),
                TypeDefinition::builder().shape(shape).size(bits).build()
            )]
        );
        assert_eq!(graph.original().properties().len(), 2);
        assert_eq!(graph.widths().widths().len(), 1);
        let graph_baseline = memory.retained_bytes();
        let id = TypeId::from_digest([1; 32]);
        let other = TypeId::from_digest([2; 32]);
        let expected = BTreeMap::from([(
            id,
            TypeDefinition::builder().shape(shape).size(bits).build(),
        )]);
        let mut comparison_checks = 0;
        let compared = graph
            .compare(id, other, &mut || {
                comparison_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        let oracle = precision_types::TypeComparison::compare(id, other, &expected);
        assert_eq!(compared.comparison(), &oracle);
        drop(compared);
        assert_stops(
            &memory,
            graph_baseline,
            comparison_checks,
            |mut checkpoint| graph.compare(id, other, &mut checkpoint),
        );
        assert_graph_integer(&memory, &graph, id, &expected);
        drop(graph);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            super::super::typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut checkpoint)
        });
        drop(widths);
        drop(original);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_type_width_ranking_applies_original_numeric_evidence() {
        use super::super::{
            assessed_claims::AssessedClaims, scalar_resolution::ScalarResolution,
            value_claims::ValueClaims,
        };
        use precision_binary_model::BitCount;

        let claims = [
            type_definition_claim(
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(32),
                },
                SourceClass::AnalysisHeuristic,
                "declaration",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::MinimumSize {
                    bits: BitCount::new(64),
                },
                SourceClass::BinaryDerivedProof,
                "proof",
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (fact, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = ScalarResolution::decide_constrained(
            fact,
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::DataType {
                    assertion: crate::DataTypeAssertion::Size { bits },
                } => Some(bits),
                _ => None,
            }),
            |bits| bits.get() < 64,
        );
        let original = group.original_type_size(&mut || Ok::<_, Stop>(())).unwrap();
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .constrained_type_size(&inputs, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_ne!(original.scalar().value(), actual.scalar().value());
        assert_eq!(actual.scalar().value(), &expected.value);
        assert_eq!(
            actual
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.conflict(), expected.conflict.as_ref());
        drop(actual);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            group.constrained_type_size(&inputs, &mut checkpoint)
        });
        let mut collection_checks = 0;
        let widths =
            super::super::typing::ScopedConstrainedWidths::collect(&assessed, &inputs, &mut || {
                collection_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(widths.widths().len(), 1);
        assert_eq!(widths.widths()[0].0, fact);
        assert_eq!(widths.widths()[0].1.scalar().value(), &expected.value);
        drop(widths);
        assert_stops(&memory, baseline, collection_checks, |mut checkpoint| {
            super::super::typing::ScopedConstrainedWidths::collect(
                &assessed,
                &inputs,
                &mut checkpoint,
            )
        });
        drop(original);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    fn contested_type_properties() -> [Claim; 4] {
        use precision_types::{PrimitiveEncoding, TypeShape};

        [
            type_definition_claim(
                crate::DataTypeAssertion::Shape {
                    shape: TypeShape::Primitive {
                        encoding: PrimitiveEncoding::SignedInteger,
                    },
                },
                SourceClass::HumanDecision,
                "first",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::Shape {
                    shape: TypeShape::Primitive {
                        encoding: PrimitiveEncoding::Float,
                    },
                },
                SourceClass::HumanDecision,
                "second",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::Size {
                    bits: precision_binary_model::BitCount::new(32),
                },
                SourceClass::HumanDecision,
                "first",
            ),
            type_definition_claim(
                crate::DataTypeAssertion::Size {
                    bits: precision_binary_model::BitCount::new(64),
                },
                SourceClass::HumanDecision,
                "second",
            ),
        ]
    }

    #[test]
    fn checked_type_definition_properties_keep_original_contests() {
        use super::super::{
            assessed_claims::AssessedClaims, scalar_resolution::ScalarResolution,
            value_claims::ValueClaims,
        };
        let claims = contested_type_properties();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let mut cursor = 0;
        let mut seen = 0;
        while let Some((fact, group)) = assessed
            .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
            .unwrap()
        {
            match fact.component() {
                Some(crate::FactComponent::TypeShape {}) => {
                    let expected = ScalarResolution::decide(
                        fact,
                        ValueClaims::collect(group.entries(), |claim| {
                            match claim.content().value() {
                                FactValue::DataType {
                                    assertion: crate::DataTypeAssertion::Shape { shape },
                                } => Some(shape),
                                _ => None,
                            }
                        }),
                        None,
                    );
                    let actual = group
                        .original_type_shape(&mut || Ok::<_, Stop>(()))
                        .unwrap();
                    assert_eq!(actual.scalar().value(), &expected.value);
                    assert_eq!(actual.conflict(), expected.conflict.as_ref());
                    seen += 1;
                }
                Some(crate::FactComponent::TypeSize {}) => {
                    let expected = ScalarResolution::decide(
                        fact,
                        ValueClaims::collect(group.entries(), |claim| {
                            match claim.content().value() {
                                FactValue::DataType {
                                    assertion: crate::DataTypeAssertion::Size { bits },
                                } => Some(bits),
                                _ => None,
                            }
                        }),
                        None,
                    );
                    let actual = group.original_type_size(&mut || Ok::<_, Stop>(())).unwrap();
                    assert_eq!(actual.scalar().value(), &expected.value);
                    assert_eq!(actual.conflict(), expected.conflict.as_ref());
                    seen += 1;
                }
                _ => panic!("unexpected type property"),
            }
        }
        assert_eq!(seen, 2);
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let definitions =
            super::super::typing::ScopedOriginalTypeDefinitions::collect(&assessed, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(definitions.properties().len(), 2);
        assert!(definitions.properties().iter().any(|property| matches!(
            property,
            super::super::typing::ScopedOriginalTypeDefinition::Shape { .. }
        )));
        assert!(definitions.properties().iter().any(|property| matches!(
            property,
            super::super::typing::ScopedOriginalTypeDefinition::Size { .. }
        )));
        drop(definitions);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            super::super::typing::ScopedOriginalTypeDefinitions::collect(&assessed, &mut checkpoint)
        });
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_original_prototype_preserves_ties_and_sibling_account() {
        use super::super::{
            assessed_claims::AssessedClaims, scalar_resolution::ScalarResolution,
            value_claims::ValueClaims,
        };
        let claims = [
            prototype_count_claim(2, "first"),
            prototype_count_claim(3, "second"),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = ScalarResolution::decide(
            group.fact(),
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::Prototype { assertion } => Some(assertion),
                _ => None,
            }),
            None,
        );
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .original_prototype(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(actual.scalar().value(), &expected.value);
        assert_eq!(
            actual
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.conflict(), expected.conflict.as_ref());
        drop(actual);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.original_prototype(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn constrained_prototype_matches_direct_evidence_and_preserves_first_stop() {
        let cases = [
            vec![
                prototype_count_claim_with_source(2, SourceClass::DebugInformation, "automatic"),
                prototype_count_claim_with_source(3, SourceClass::BinaryDerivedProof, "proof"),
            ],
            vec![
                prototype_count_claim_with_source(2, SourceClass::HumanDecision, "human"),
                prototype_count_claim_with_source(3, SourceClass::BinaryDerivedProof, "proof"),
            ],
            vec![
                prototype_count_claim_with_source(2, SourceClass::DebugInformation, "automatic"),
                prototype_count_claim_with_source(3, SourceClass::DynamicObservation, "dynamic"),
            ],
        ];
        for claims in cases {
            assert_constrained_prototype(&claims);
        }
    }

    fn assert_prototype_evidence(
        retained: Option<
            &super::super::typing::ScopedPrototypeEvidenceSupports<'_, '_, ResourceBounds>,
        >,
        expected: &super::super::fact_resolution::FactResolution,
    ) {
        let expected_evidence = expected
            .conflicts
            .iter()
            .filter_map(|conflict| conflict.constraint())
            .find_map(|constraint| match constraint {
                crate::ConstraintViolation::PrototypeEvidence {
                    declarations,
                    evidence,
                    ..
                } => Some((declarations, evidence)),
                _ => None,
            });
        match (retained, expected_evidence) {
            (None, None) => {}
            (Some(retained), Some((declarations, evidence))) => {
                assert_eq!(retained.declarations().len(), declarations.len());
                assert_eq!(retained.evidence().len(), evidence.len());
                for (actual, expected) in retained.declarations().iter().zip(declarations) {
                    assert_eq!(actual.value(), expected.value());
                    assert_eq!(actual.claims(), expected.claims());
                }
                for (actual, expected) in retained.evidence().iter().zip(evidence) {
                    assert_eq!(actual.value(), expected.value());
                    assert_eq!(actual.claims(), expected.claims());
                }
            }
            _ => panic!("prototype evidence differs"),
        }
    }

    fn assert_constrained_prototype(claims: &[Claim]) {
        use super::super::{
            assessed_claims::AssessedClaims, effective_value::EffectiveValue, typing,
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let graph = typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = typing::resolve_prototype(
            group.fact(),
            group.entries(),
            &inputs,
            &typing::TypeContext::default(),
        );
        let EffectiveValue::Prototype { assertion } = &expected.value else {
            panic!("expected prototype");
        };
        let original = group.original_prototype(&mut || Ok::<_, Stop>(())).unwrap();
        let original_baseline = memory.retained_bytes();
        let mut evidence_checks = 0;
        let retained = typing::ScopedPrototypeEvidenceSupports::collect(
            &group,
            original.scalar(),
            &inputs,
            &graph,
            &mut || {
                evidence_checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        assert_prototype_evidence(retained.as_ref(), &expected);
        drop(retained);
        assert_stops(
            &memory,
            original_baseline,
            evidence_checks,
            |mut checkpoint| {
                typing::ScopedPrototypeEvidenceSupports::collect(
                    &group,
                    original.scalar(),
                    &inputs,
                    &graph,
                    &mut checkpoint,
                )
            },
        );
        drop(original);
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .constrained_prototype(&inputs, &graph, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(actual.scalar().value(), assertion);
        assert_eq!(
            actual
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        drop(actual);
        assert_stops(&memory, baseline, checks, |mut checkpoint| {
            group.constrained_prototype(&inputs, &graph, &mut checkpoint)
        });
        drop(group);
        drop(graph);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn constrained_prototype_uses_original_effective_type_graph() {
        use super::super::{
            assessed_claims::AssessedClaims, effective_value::EffectiveValue, typing,
        };
        use precision_binary_model::BitCount;
        use precision_types::TypeId;
        let left = TypeId::from_digest([1; 32]);
        let right = TypeId::from_digest([2; 32]);
        let claims = [
            type_definition_claim_for(
                left,
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(16),
                },
                SourceClass::HumanDecision,
                "left",
            ),
            type_definition_claim_for(
                right,
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(32),
                },
                SourceClass::HumanDecision,
                "right",
            ),
            prototype_type_claim(left, SourceClass::DebugInformation, "automatic"),
            prototype_type_claim(right, SourceClass::BinaryDerivedProof, "proof"),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let expected = crate::resolve(&claims, &policy, &inputs);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let graph = typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let mut cursor = 0;
        let group = loop {
            let (fact, group) = assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            if fact.kind() == crate::FactKind::Prototype {
                break group;
            }
        };
        let original = expected.fact(&group.fact()).unwrap();
        let EffectiveValue::Prototype { assertion } = original.value() else {
            panic!("expected prototype");
        };
        let original_scalar = group.original_prototype(&mut || Ok::<_, Stop>(())).unwrap();
        let retained = typing::ScopedPrototypeEvidenceSupports::collect(
            &group,
            original_scalar.scalar(),
            &inputs,
            &graph,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap()
        .expect("expected type evidence");
        let (declarations, evidence, comparisons, definitions) = expected
            .conflicts()
            .iter()
            .filter_map(|conflict| conflict.constraint())
            .find_map(|constraint| match constraint {
                crate::ConstraintViolation::PrototypeEvidence {
                    declarations,
                    evidence,
                    comparisons,
                    definitions,
                } => Some((declarations, evidence, comparisons, definitions)),
                _ => None,
            })
            .expect("expected original type evidence");
        assert_eq!(retained.declarations().len(), declarations.len());
        assert_eq!(retained.evidence().len(), evidence.len());
        for (actual, expected) in retained.declarations().iter().zip(declarations) {
            assert_eq!(actual.value(), expected.value());
            assert_eq!(actual.claims(), expected.claims());
        }
        for (actual, expected) in retained.evidence().iter().zip(evidence) {
            assert_eq!(actual.value(), expected.value());
            assert_eq!(actual.claims(), expected.claims());
        }
        let comparison_baseline = memory.retained_bytes();
        let mut comparison_checks = 0;
        let retained_comparisons =
            typing::ScopedConstraintComparisons::collect(&retained, &graph, &mut || {
                comparison_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(retained_comparisons.comparisons().len(), comparisons.len());
        for (actual, expected) in retained_comparisons.comparisons().iter().zip(comparisons) {
            assert_eq!(actual.comparison(), expected);
            wire_test_support::assert_root(
                &actual.wire_view(),
                &serde_json::to_value(expected).unwrap(),
            );
        }
        let definition_baseline = memory.retained_bytes();
        let mut definition_checks = 0;
        let retained_definitions = typing::ScopedConstraintDefinitions::collect(
            &retained_comparisons,
            &[],
            &graph,
            &mut || {
                definition_checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        assert_eq!(retained_definitions.properties().len(), definitions.len());
        for (actual, expected) in retained_definitions.properties().iter().zip(definitions) {
            assert_eq!(actual.fact(), expected.fact());
            assert_eq!(actual.support().claims(), expected.support().claims());
            assert_eq!(
                actual
                    .support()
                    .assertion()
                    .borrowed()
                    .compare_checked(expected.support().value().into(), &mut || Ok::<_, Stop>(()))
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
            wire_test_support::assert_root(actual, &serde_json::to_value(expected).unwrap());
        }
        drop(retained_definitions);
        for stop_at in 1..=definition_checks {
            let mut reached = 0;
            let stopped = typing::ScopedConstraintDefinitions::collect(
                &retained_comparisons,
                &[],
                &graph,
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), definition_baseline);
        }
        drop(retained_comparisons);
        for stop_at in 1..=comparison_checks {
            let mut reached = 0;
            let stopped =
                typing::ScopedConstraintComparisons::collect(&retained, &graph, &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), comparison_baseline);
        }
        drop(retained);
        drop(original_scalar);
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .constrained_prototype(&inputs, &graph, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(actual.scalar().value(), assertion);
        assert_eq!(
            actual
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            original.standings().iter().collect::<Vec<_>>()
        );
        assert!(actual.scalar().contest().refuted());
        let original_scalar = group.original_prototype(&mut || Ok::<_, Stop>(())).unwrap();
        let conflict_baseline = memory.retained_bytes();
        let mut conflict_checks = 0;
        let supports = typing::ScopedPrototypeEvidenceSupports::collect(
            &group,
            original_scalar.scalar(),
            &inputs,
            &graph,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap()
        .expect("expected retained supports");
        let conflict = typing::ScopedPrototypeConflict::from_supports(
            &group,
            supports,
            actual.scalar(),
            &graph,
            &mut || {
                conflict_checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        let expected_conflict = expected
            .conflicts()
            .iter()
            .find(|conflict| {
                matches!(
                    conflict.constraint(),
                    Some(crate::ConstraintViolation::PrototypeEvidence { .. })
                )
            })
            .unwrap();
        assert_eq!(conflict.id(), expected_conflict.id());
        assert_eq!(conflict.fact(), expected_conflict.fact());
        assert_eq!(conflict.outcome(), expected_conflict.outcome());
        assert_eq!(conflict.claims(), expected_conflict.claims());
        wire_test_support::assert_root(
            &conflict,
            &serde_json::to_value(expected_conflict).unwrap(),
        );
        assert_eq!(conflict.supports().declarations().len(), declarations.len());
        assert_eq!(conflict.supports().evidence().len(), evidence.len());
        assert_eq!(
            conflict.comparisons().comparisons().len(),
            comparisons.len()
        );
        assert_eq!(conflict.definitions().properties().len(), definitions.len());
        drop(conflict);
        for stop_at in 1..=conflict_checks {
            let mut reached = 0;
            let supports = typing::ScopedPrototypeEvidenceSupports::collect(
                &group,
                original_scalar.scalar(),
                &inputs,
                &graph,
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap()
            .expect("expected retained supports");
            let stopped = typing::ScopedPrototypeConflict::from_supports(
                &group,
                supports,
                actual.scalar(),
                &graph,
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), conflict_baseline);
        }
        drop(original_scalar);
        drop(actual);
        let mut complete_checks = 0;
        let complete = group
            .prototype(&inputs, &graph, &mut || {
                complete_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&complete, &serde_json::to_value(original.value()).unwrap());
        assert_eq!(
            complete.standings().iter().collect::<Vec<_>>(),
            original.standings().iter().collect::<Vec<_>>()
        );
        assert_eq!(complete.ranked_conflict(), expected.conflicts().iter().find(|conflict| conflict.fact() == group.fact() && conflict.constraint().is_none()));
        let complete_constraint = complete
            .constraint()
            .expect("expected retained prototype constraint");
        assert_eq!(complete_constraint.id(), expected_conflict.id());
        wire_test_support::assert_root(
            complete_constraint,
            &serde_json::to_value(expected_conflict).unwrap(),
        );
        drop(complete);
        for stop_at in 1..=complete_checks {
            let mut reached = 0;
            let stopped = group.prototype(&inputs, &graph, &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.constrained_prototype(&inputs, &graph, &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(graph);
        drop(assessed);
        let scoped_facts = super::super::scoped_resolved_facts::ScopedResolvedFacts::collect(
            &claims,
            &policy,
            &inputs,
            &memory,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        assert_eq!(scoped_facts.facts().len(), expected.facts().len());
        for (actual, expected) in scoped_facts.facts().iter().zip(expected.facts()) {
            assert_eq!(actual.fact(), expected.fact());
            assert_eq!(actual.standings(), expected.standings());
            wire_test_support::assert_root(
                actual.value(),
                &serde_json::to_value(expected.value()).unwrap(),
            );
            assert!(
                scoped_facts
                    .fact(&actual.fact(), &mut || Ok::<_, Stop>(()))
                    .unwrap()
                    .is_some()
            );
        }
        drop(scoped_facts);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn constrained_data_type_uses_original_integer_graph_and_first_stop() {
        use super::super::{
            assessed_claims::AssessedClaims, effective_value::EffectiveValue, typing,
        };
        use precision_binary_model::BitCount;
        use precision_types::{IntegerValue, PrimitiveEncoding, TypeId, TypeShape};
        let type_id = TypeId::from_digest([1; 32]);
        let element = Element::new(
            InputIdentity::of_content(b"image"),
            StageAddress::RuntimeImage(VirtualAddress::new(1)),
        );
        let data = |assertion, source, author: &str| {
            let record = AttributionRecord::builder()
                .client(ClientName::new("test").unwrap())
                .author(AuthorName::new(author).unwrap())
                .build();
            Claim::new(
                ClaimContent::builder()
                    .bounds(&ResourceBounds::default())
                    .element(element)
                    .value(FactValue::DataType { assertion })
                    .source(source)
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("test").unwrap())
                            .version(ProducerVersion::new("1.0.0").unwrap())
                            .build(),
                    )
                    .attribution(TrackingLevel::Complete.project(&record))
                    .evidence(EvidenceClass::Exact)
                    .build()
                    .unwrap(),
            )
        };
        let claims = [
            type_definition_claim_for(
                type_id,
                crate::DataTypeAssertion::Shape {
                    shape: TypeShape::Primitive {
                        encoding: PrimitiveEncoding::SignedInteger,
                    },
                },
                SourceClass::HumanDecision,
                "shape",
            ),
            type_definition_claim_for(
                type_id,
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(8),
                },
                SourceClass::HumanDecision,
                "size",
            ),
            data(
                crate::DataTypeAssertion::Type { type_id },
                SourceClass::DebugInformation,
                "automatic",
            ),
            data(
                crate::DataTypeAssertion::ObservedInteger {
                    value: IntegerValue::from_signed_bytes_be(&[1, 0]),
                },
                SourceClass::DynamicObservation,
                "observed",
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let expected = crate::resolve(&claims, &policy, &inputs);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let graph = typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let mut cursor = 0;
        let group = loop {
            let (fact, group) = assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            if fact.element() == element {
                break group;
            }
        };
        let original = expected.fact(&group.fact()).unwrap();
        let EffectiveValue::DataType { assertion } = original.value() else {
            panic!("expected data type");
        };
        let original_scalar = group
            .original_data_type_scalar(&mut || Ok::<_, Stop>(()))
            .unwrap();
        let evidence_baseline = memory.retained_bytes();
        let mut evidence_checks = 0;
        let retained = typing::ScopedDataTypeEvidenceSupports::collect(
            &group,
            &original_scalar,
            &inputs,
            &graph,
            &mut || {
                evidence_checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap()
        .expect("expected data type evidence");
        let (declarations, evidence) = expected
            .conflicts()
            .iter()
            .filter_map(|conflict| conflict.constraint())
            .find_map(|constraint| match constraint {
                crate::ConstraintViolation::DataTypeEvidence {
                    declarations,
                    evidence,
                    ..
                } => Some((declarations, evidence)),
                _ => None,
            })
            .expect("expected original data type evidence");
        assert_eq!(retained.declarations().len(), declarations.len());
        assert_eq!(retained.evidence().len(), evidence.len());
        for (actual, expected) in retained
            .declarations()
            .iter()
            .zip(declarations)
            .chain(retained.evidence().iter().zip(evidence))
        {
            assert_eq!(actual.claims(), expected.claims());
            wire_test_support::assert_root(actual, &serde_json::to_value(expected).unwrap());
        }
        drop(retained);
        for stop_at in 1..=evidence_checks {
            let mut reached = 0;
            let stopped = typing::ScopedDataTypeEvidenceSupports::collect(
                &group,
                &original_scalar,
                &inputs,
                &graph,
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), evidence_baseline);
        }
        drop(original_scalar);
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .constrained_data_type(&inputs, &graph, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&actual, &serde_json::to_value(assertion).unwrap());
        assert_eq!(
            actual.contest().standings().iter().collect::<Vec<_>>(),
            original.standings().iter().collect::<Vec<_>>()
        );
        assert!(actual.contest().refuted());
        let original_scalar = group
            .original_data_type_scalar(&mut || Ok::<_, Stop>(()))
            .unwrap();
        let retained = typing::ScopedDataTypeEvidenceSupports::collect(
            &group,
            &original_scalar,
            &inputs,
            &graph,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap()
        .unwrap();
        let retained_conflict = typing::ScopedDataTypeConflict::from_supports(
            &group,
            retained,
            &actual,
            &graph,
            &mut || Ok::<_, Stop>(()),
        )
        .unwrap();
        let expected_conflict = expected
            .conflicts()
            .iter()
            .find(|conflict| {
                matches!(
                    conflict.constraint(),
                    Some(crate::ConstraintViolation::DataTypeEvidence { .. })
                )
            })
            .unwrap();
        assert_eq!(retained_conflict.id(), expected_conflict.id());
        assert_eq!(retained_conflict.outcome(), expected_conflict.outcome());
        assert_eq!(retained_conflict.claims(), expected_conflict.claims());
        assert_eq!(retained_conflict.integers().checks().len(), 1);
        wire_test_support::assert_root(
            &retained_conflict,
            &serde_json::to_value(expected_conflict).unwrap(),
        );
        drop(retained_conflict);
        drop(original_scalar);
        drop(actual);
        let complete = group
            .data_type(&inputs, &graph, &mut || Ok::<_, Stop>(()))
            .unwrap();
        wire_test_support::assert_root(&complete, &serde_json::to_value(original.value()).unwrap());
        assert_eq!(
            complete.standings().iter().collect::<Vec<_>>(),
            original.standings().iter().collect::<Vec<_>>()
        );
        assert_eq!(complete.ranked_conflict(), expected.conflicts().iter().find(|conflict| conflict.fact() == group.fact() && conflict.constraint().is_none()));
        wire_test_support::assert_root(
            complete.constraint().unwrap(),
            &serde_json::to_value(expected_conflict).unwrap(),
        );
        drop(complete);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.constrained_data_type(&inputs, &graph, &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(graph);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn prototype_constraints_use_constrained_widths_not_original_contests() {
        use super::super::{assessed_claims::AssessedClaims, typing};
        use precision_binary_model::BitCount;
        use precision_types::{TypeId, TypeRelation};

        let left = TypeId::from_digest([1; 32]);
        let right = TypeId::from_digest([2; 32]);
        let claims = [
            type_definition_claim_for(
                left,
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(8),
                },
                SourceClass::DebugInformation,
                "automatic-width",
            ),
            type_definition_claim_for(
                left,
                crate::DataTypeAssertion::MinimumSize {
                    bits: BitCount::new(16),
                },
                SourceClass::BinaryDerivedProof,
                "minimum-proof",
            ),
            type_definition_claim_for(
                right,
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(16),
                },
                SourceClass::HumanDecision,
                "human-width",
            ),
            return_prototype_claim(left, SourceClass::HumanDecision, "human-return"),
            return_prototype_claim(right, SourceClass::BinaryDerivedProof, "return-proof"),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let expected = crate::resolve(&claims, &policy, &inputs);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let graph = typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let comparison = graph
            .compare(right, left, &mut || Ok::<_, Stop>(()))
            .unwrap();
        assert!(matches!(
            comparison.comparison().relation(),
            TypeRelation::Unknown
        ));
        let mut cursor = 0;
        let group = loop {
            let (fact, group) = assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            if fact.kind() == crate::FactKind::Prototype {
                break group;
            }
        };
        let actual = group
            .prototype(&inputs, &graph, &mut || Ok::<_, Stop>(()))
            .unwrap();
        assert!(actual.constraint().is_none());
        let owned = expected.fact(&group.fact()).unwrap();
        wire_test_support::assert_root(&actual, &serde_json::to_value(owned.value()).unwrap());
        assert_eq!(actual.standings(), owned.standings());
        assert!(
            !expected
                .conflicts()
                .iter()
                .any(|conflict| conflict.fact() == group.fact()
                    && matches!(
                        conflict.constraint(),
                        Some(crate::ConstraintViolation::PrototypeEvidence { .. })
                    ))
        );
    }

    fn prototype_comparison_claims() -> [Claim; 8] {
        use precision_binary_model::BitCount;
        use precision_types::TypeId;

        let ids = [
            TypeId::from_digest([1; 32]),
            TypeId::from_digest([2; 32]),
            TypeId::from_digest([3; 32]),
            TypeId::from_digest([4; 32]),
        ];
        [
            type_definition_claim_for(
                ids[0],
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(8),
                },
                SourceClass::HumanDecision,
                "size one",
            ),
            type_definition_claim_for(
                ids[1],
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(16),
                },
                SourceClass::HumanDecision,
                "size two",
            ),
            type_definition_claim_for(
                ids[2],
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(24),
                },
                SourceClass::HumanDecision,
                "size three",
            ),
            type_definition_claim_for(
                ids[3],
                crate::DataTypeAssertion::Size {
                    bits: BitCount::new(32),
                },
                SourceClass::HumanDecision,
                "size four",
            ),
            prototype_type_claim(ids[0], SourceClass::HumanDecision, "declaration one"),
            prototype_type_claim(ids[1], SourceClass::HumanDecision, "declaration two"),
            prototype_type_claim(ids[2], SourceClass::BinaryDerivedProof, "proof one"),
            prototype_type_claim(ids[3], SourceClass::BinaryDerivedProof, "proof two"),
        ]
    }

    #[test]
    fn prototype_resolution_retains_distinct_comparisons_and_all_definition_supports() {
        use super::super::{assessed_claims::AssessedClaims, typing};
        let claims = prototype_comparison_claims();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let expected = crate::resolve(&claims, &policy, &inputs);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let graph = typing::ScopedTypeGraph::collect(&assessed, &inputs, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let mut cursor = 0;
        let group = loop {
            let (fact, group) = assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            if fact.kind() == crate::FactKind::Prototype {
                break group;
            }
        };
        let expected_fact = expected.fact(&group.fact()).unwrap();
        let expected_conflict = expected
            .conflicts()
            .iter()
            .find(|conflict| {
                matches!(
                    conflict.constraint(),
                    Some(crate::ConstraintViolation::PrototypeEvidence { .. })
                )
            })
            .unwrap();
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .prototype(&inputs, &graph, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(
            &actual,
            &serde_json::to_value(expected_fact.value()).unwrap(),
        );
        let conflict = actual
            .constraint()
            .expect("expected retained prototype evidence");
        assert_eq!(conflict.comparisons().comparisons().len(), 4);
        assert_eq!(conflict.definitions().properties().len(), 4);
        assert_eq!(conflict.claims().len(), claims.len());
        assert_eq!(conflict.id(), expected_conflict.id());
        wire_test_support::assert_root(conflict, &serde_json::to_value(expected_conflict).unwrap());
        drop(actual);
        let stop_at = checks / 2;
        assert!(stop_at > 0);
        let mut reached = 0;
        let stopped = group.prototype(&inputs, &graph, &mut || {
            reached += 1;
            if reached == stop_at {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            stopped,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), baseline);
        drop(group);
        drop(graph);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_references_preserve_membership_conflict_and_siblings() {
        use super::super::assessed_claims::AssessedClaims;
        let claims = [
            reference_claim(crate::Membership::Included, "first"),
            reference_claim(crate::Membership::Excluded, "second"),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected =
            super::super::reference_resolver::resolve_references(group.fact(), group.entries());
        let super::super::effective_value::EffectiveValue::CrossReferences { references } =
            &expected.value
        else {
            panic!("expected references");
        };
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .references(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        {
            let scoped_value = actual.wire_value();
            let projection =
                super::super::effective_value_projection::EffectiveValueProjection::CrossReferences(
                    &scoped_value,
                );
            wire_test_support::assert_root(
                &projection,
                &serde_json::to_value(&expected.value).unwrap(),
            );
        }
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.closed_by(), references.closed_by());
        assert_eq!(actual.members().len(), references.entries().len());
        for (member, expected_member) in actual.members().iter().zip(references.entries()) {
            assert_eq!(member.member(), *expected_member.member());
            assert_eq!(member.scalar().value(), expected_member.membership());
            let scope = crate::ConflictMember::CrossReference {
                reference: member.member(),
            };
            assert_eq!(
                member.conflict(),
                expected
                    .conflicts
                    .iter()
                    .find(|conflict| conflict.member() == Some(scope))
            );
        }
        drop(actual);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.references(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_comments_preserve_source_order_text_and_siblings() {
        use super::super::assessed_claims::AssessedClaims;
        let claims = [
            comment_claim("résultat", SourceClass::HumanDecision, "first"),
            comment_claim("debug", SourceClass::DebugInformation, "second"),
            comment_claim("second debug", SourceClass::DebugInformation, "third"),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = super::super::comment_resolver::resolve_comments(group.entries());
        let super::super::effective_value::EffectiveValue::Comments { groups } = &expected.value
        else {
            panic!("expected comments");
        };
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .comments(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(actual.groups(), groups);
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        wire_test_support::assert_root(&actual, &serde_json::to_value(&expected.value).unwrap());
        drop(actual);
        assert_eq!(memory.retained_bytes(), baseline);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.comments(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn filtered_proposals_invoke_the_selector_once_per_live_claim() {
        use super::super::assessed_claims::AssessedClaims;

        let claims = [
            name_claim_with_role(
                "primary",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Primary,
            ),
            name_claim_with_role(
                "first",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
            name_claim_with_role(
                "second",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let mut calls = 0;
        let selected = group
            .value_claims(
                &mut |claim, _| {
                    calls += 1;
                    Ok(match claim.content().value() {
                        FactValue::Name {
                            name,
                            role: crate::NameRole::Primary,
                        } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        assert_eq!(calls, claims.len());
        assert_eq!(selected.proposals().len(), 1);
        assert_eq!(selected.proposals()[0].value.as_str(), "primary");
        assert_eq!(selected.proposals.capacity(), 1);
        drop(selected);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn filtered_proposals_progress_at_the_measured_live_bound() {
        use super::super::assessed_claims::AssessedClaims;

        #[expect(clippy::unnecessary_wraps, reason = "the signature of a selector")]
        fn select_primary<'a>(
            claim: &'a crate::Claim,
            _: &mut dyn FnMut() -> Result<(), Stop>,
        ) -> Result<Option<&'a crate::SymbolName>, Stop> {
            Ok(match claim.content().value() {
                FactValue::Name {
                    name,
                    role: crate::NameRole::Primary,
                } => Some(name),
                _ => None,
            })
        }

        let mut claims: Vec<_> = (0..64)
            .map(|index| {
                name_claim_with_role(
                    &format!("alias{index}"),
                    SourceClass::HumanDecision,
                    None,
                    crate::NameRole::Alias,
                )
            })
            .collect();
        claims.push(name_claim_with_role(
            "primary",
            SourceClass::HumanDecision,
            None,
            crate::NameRole::Primary,
        ));
        let admission = Admission {
            memory_limit: Cell::new(u64::MAX),
            peak: Cell::new(0),
            bounds: ResourceBounds::default(),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let baseline = memory.retained_bytes();
        admission.peak.set(0);
        let selected = group
            .value_claims(&mut select_primary, &mut || Ok::<_, Stop>(()))
            .unwrap();
        let peak = admission.peak.get();
        assert!(peak > baseline);
        assert_eq!(selected.proposals().len(), 1);
        assert_eq!(selected.proposals.capacity(), 1);
        drop(selected);
        assert_eq!(memory.retained_bytes(), baseline);
        admission.memory_limit.set(peak - 1);
        let refused = group.value_claims(&mut select_primary, &mut || Ok::<_, Stop>(()));
        assert!(
            matches!(refused, Err(ResolutionAdmissionError::Stopped(Stop::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
        ))) if limit == peak - 1 && attempted > limit)
        );
        assert_eq!(memory.retained_bytes(), baseline);
        admission.memory_limit.set(peak);
        let selected = group
            .value_claims(&mut select_primary, &mut || Ok::<_, Stop>(()))
            .unwrap();
        assert_eq!(selected.proposals().len(), 1);
        assert_eq!(selected.proposals()[0].value.as_str(), "primary");
        drop(selected);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn proposal_growth_preserves_all_selected_values_and_stops() {
        #[expect(clippy::unnecessary_wraps, reason = "the signature of a selector")]
        fn select_name<'a>(
            claim: &'a crate::Claim,
            _: &mut dyn FnMut() -> Result<(), Stop>,
        ) -> Result<Option<&'a crate::SymbolName>, Stop> {
            Ok(match claim.content().value() {
                FactValue::Name {
                    name,
                    role: crate::NameRole::Primary,
                } => Some(name),
                _ => None,
            })
        }
        use super::super::assessed_claims::AssessedClaims;

        let claims: Vec<_> = ["first", "second", "third", "fourth", "fifth"]
            .into_iter()
            .map(|name| {
                name_claim_with_role(
                    name,
                    SourceClass::HumanDecision,
                    None,
                    crate::NameRole::Primary,
                )
            })
            .collect();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let selected = group
            .value_claims(&mut select_name, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(selected.proposals().len(), claims.len());
        for claim in &claims {
            assert!(
                selected
                    .proposals()
                    .iter()
                    .any(|proposal| proposal.claim == claim.id())
            );
        }
        drop(selected);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.value_claims(&mut select_name, &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_name_claims_keep_primary_aliases_and_original_stop() {
        use super::super::assessed_claims::AssessedClaims;
        let claims = [
            name_claim_with_role(
                "primary",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Primary,
            ),
            name_claim_with_role(
                "zéta",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
            name_claim_with_role(
                "alpha",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .name_claims(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(actual.primary.proposals().len(), 1);
        assert_eq!(actual.primary.proposals.capacity(), 1);
        assert_eq!(actual.primary.proposals()[0].value.as_str(), "primary");
        assert_eq!(
            actual
                .aliases
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "zéta"]
        );
        for (_, identity) in &actual.aliases {
            assert_eq!(
                actual.primary.standings().get(identity),
                Some(&crate::ClaimStanding::Effective)
            );
        }
        drop(actual);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.name_claims(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_name_resolution_preserves_primary_alias_and_conflict() {
        use super::super::{assessed_claims::AssessedClaims, primary_name::PrimaryName};
        let claims = [
            name_claim_with_role(
                "primary",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Primary,
            ),
            name_claim_with_role(
                "primary",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
            name_claim_with_role(
                "zéta",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
            name_claim_with_role(
                "alpha",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = super::super::name_resolver::resolve_names(group.fact(), group.entries());
        let super::super::effective_value::EffectiveValue::Name { primary, aliases } =
            &expected.value
        else {
            panic!("expected names");
        };
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let actual = group
            .names(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        wire_test_support::assert_root(&actual, &serde_json::to_value(&expected.value).unwrap());
        match primary {
            PrimaryName::Absent => assert_eq!(actual.primary().len(), 0),
            PrimaryName::Resolved { name } => {
                assert_eq!(actual.primary(), std::slice::from_ref(name));
            }
            PrimaryName::Unresolved { candidates } => assert_eq!(actual.primary(), candidates),
        }
        assert_eq!(actual.aliases(), aliases);
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.conflict(), expected.conflicts.first());
        drop(actual);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = group.names(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), baseline);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
    }

    #[test]
    fn checked_name_resolution_keeps_absent_and_tied_primary_states() {
        use super::super::{assessed_claims::AssessedClaims, primary_name::PrimaryName};
        let cases = [
            vec![name_claim_with_role(
                "alias",
                SourceClass::HumanDecision,
                None,
                crate::NameRole::Alias,
            )],
            vec![
                name_claim_with_role(
                    "first",
                    SourceClass::HumanDecision,
                    None,
                    crate::NameRole::Primary,
                ),
                name_claim_with_role(
                    "second",
                    SourceClass::HumanDecision,
                    None,
                    crate::NameRole::Primary,
                ),
                name_claim_with_role(
                    "alias",
                    SourceClass::HumanDecision,
                    None,
                    crate::NameRole::Alias,
                ),
            ],
        ];
        for claims in cases {
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let unique =
                UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
            let policy = crate::Policy::default();
            let inputs = [InputIdentity::of_content(b"image")];
            let assessed =
                AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(()))
                    .unwrap();
            let (_, group) = assessed
                .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            let expected =
                super::super::name_resolver::resolve_names(group.fact(), group.entries());
            let super::super::effective_value::EffectiveValue::Name { primary, aliases } =
                &expected.value
            else {
                panic!("expected names");
            };
            let actual = group.names(&mut || Ok::<_, Stop>(())).unwrap();
            wire_test_support::assert_root(
                &actual,
                &serde_json::to_value(&expected.value).unwrap(),
            );
            match primary {
                PrimaryName::Absent => assert_eq!(actual.primary().len(), 0),
                PrimaryName::Resolved { name } => {
                    assert_eq!(actual.primary(), std::slice::from_ref(name));
                }
                PrimaryName::Unresolved { candidates } => assert_eq!(actual.primary(), candidates),
            }
            assert_eq!(actual.aliases(), aliases);
            assert_eq!(actual.conflict(), expected.conflicts.first());
            assert_eq!(
                actual.standings().iter().collect::<Vec<_>>(),
                expected.standings.iter().collect::<Vec<_>>()
            );
        }
    }

    fn assert_resolved_call_targets(
        group: &super::super::assessed_group::AssessedGroup<'_, '_, '_, '_, ResourceBounds>,
        memory: &ScopedMemory<'_, ResourceBounds>,
        expected_fact: &super::super::fact_resolution::FactResolution,
    ) {
        let super::super::effective_value::EffectiveValue::CallTargets { targets } =
            &expected_fact.value
        else {
            panic!("expected call targets");
        };
        let result = group.call_targets(&mut || Ok::<_, Stop>(())).unwrap();
        assert_eq!(
            result.standings().iter().collect::<Vec<_>>(),
            expected_fact.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(result.closed_by(), targets.closed_by());
        for (actual, expected) in result.members().iter().zip(targets.entries()) {
            assert_eq!(actual.member(), *expected.member());
            assert_eq!(actual.scalar().value(), expected.membership());
            let scope = crate::ConflictMember::CallTarget {
                target: actual.member(),
            };
            assert_eq!(
                actual.conflict(),
                expected_fact
                    .conflicts
                    .iter()
                    .find(|conflict| conflict.member() == Some(scope))
            );
        }
        drop(result);
        let baseline = memory.retained_bytes();
        let mut checks = 0;
        let result = group
            .call_targets(&mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        drop(result);
        assert_eq!(memory.retained_bytes(), baseline);
        assert_stops(memory, baseline, checks, |mut checkpoint| {
            group.call_targets(&mut checkpoint)
        });
    }

    #[test]
    fn checked_set_members_preserve_semantic_order_and_live_sibling() {
        use super::super::{
            assessed_claims::AssessedClaims,
            set::{ScopedSetMember, ScopedSetMembers},
        };
        let claims = [
            target_claim(&[9, 3], "first", false),
            target_claim(&[7, 3], "second", false),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let values = group
            .value_claims(
                &mut |claim, _| {
                    Ok(match claim.content().value() {
                        FactValue::CallTargets { targets } => Some(targets),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let baseline = memory.retained_bytes();
        let mut count = 0;
        let members = ScopedSetMembers::collect(
            &group,
            &values,
            |target| Some(crate::ConflictMember::CallTarget { target: *target }),
            |scope| Some(scope.address()),
            &mut || {
                count += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        let expected: Vec<_> = [3, 7, 9]
            .into_iter()
            .map(|target| StageAddress::RuntimeImage(VirtualAddress::new(target)))
            .collect();
        assert_eq!(members.members(), expected);
        let expected_fact =
            super::super::call_target_resolver::resolve_call_targets(group.fact(), group.entries());
        let super::super::effective_value::EffectiveValue::CallTargets { targets } =
            &expected_fact.value
        else {
            panic!("expected call targets");
        };
        for (member, expected) in members.members().iter().zip(targets.entries()) {
            let scope = crate::ConflictMember::CallTarget { target: *member };
            let actual =
                ScopedSetMember::resolve(&group, &values, *member, Some(scope), false, &mut || {
                    Ok::<_, Stop>(())
                })
                .unwrap();
            assert_eq!(actual.member(), *expected.member());
            assert_eq!(actual.scalar().value(), expected.membership());
            assert_eq!(
                actual.conflict(),
                expected_fact
                    .conflicts
                    .iter()
                    .find(|conflict| conflict.member() == Some(scope))
            );
        }
        drop(members);
        assert_eq!(memory.retained_bytes(), baseline);
        assert_stops(&memory, baseline, count, |mut checkpoint| {
            ScopedSetMembers::collect(
                &group,
                &values,
                |target| Some(crate::ConflictMember::CallTarget { target: *target }),
                |scope| Some(scope.address()),
                &mut checkpoint,
            )
        });
        drop(values);
        assert_resolved_call_targets(&group, &memory, &expected_fact);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn duplicate_members_progress_with_only_distinct_member_backing() {
        use super::super::{assessed_claims::AssessedClaims, set::ScopedSetMembers};
        use precision_resource_bounds::MemoryReservation;
        let claims: Vec<_> = (0..64)
            .map(|index| target_claim(&[3], &format!("author{index}"), false))
            .collect();
        let admission = Admission {
            memory_limit: Cell::new(u64::MAX),
            peak: Cell::new(0),
            bounds: ResourceBounds::default(),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let values = group
            .value_claims(
                &mut |claim, _| {
                    Ok(match claim.content().value() {
                        FactValue::CallTargets { targets } => Some(targets),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let baseline = memory.retained_bytes();
        let exact = baseline
            + size_of::<ScopedSetMembers<'_, '_, Admission, StageAddress>>() as u64
            + size_of::<Vec<StageAddress>>() as u64
            + size_of::<[MemoryReservation<'_, '_, Admission>; 2]>() as u64
            + size_of::<StageAddress>() as u64;
        admission.memory_limit.set(exact - 1);
        let collect = |checkpoint: &mut dyn FnMut() -> Result<(), Stop>| {
            ScopedSetMembers::collect(
                &group,
                &values,
                |target| Some(crate::ConflictMember::CallTarget { target: *target }),
                |scope| Some(scope.address()),
                &mut || checkpoint(),
            )
        };
        assert!(
            matches!(collect(&mut || Ok(())), Err(ResolutionAdmissionError::Stopped(Stop::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
        ))) if limit == exact - 1 && attempted == exact)
        );
        assert_eq!(memory.retained_bytes(), baseline);
        admission.memory_limit.set(exact);
        let members = collect(&mut || Ok(())).unwrap();
        assert_eq!(
            members.members(),
            [StageAddress::RuntimeImage(VirtualAddress::new(3))]
        );
        drop(members);
        assert_eq!(memory.retained_bytes(), baseline);
        drop(values);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_switch_targets_preserve_scoped_members_and_conflicts() {
        use super::super::assessed_claims::AssessedClaims;
        let claims = [
            target_claim(&[3, 9], "first", true),
            target_claim(&[3, 7], "second", true),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected =
            super::super::switch_resolver::resolve_switch_targets(group.fact(), group.entries());
        let super::super::effective_value::EffectiveValue::SwitchTargets { targets } =
            &expected.value
        else {
            panic!("expected switch targets");
        };
        let actual = group.switch_targets(&mut || Ok::<_, Stop>(())).unwrap();
        {
            let scoped_value = actual.wire_value();
            let projection =
                super::super::effective_value_projection::EffectiveValueProjection::SwitchTargets(
                    &scoped_value,
                );
            wire_test_support::assert_root(
                &projection,
                &serde_json::to_value(&expected.value).unwrap(),
            );
        }
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.closed_by(), targets.closed_by());
        assert_eq!(actual.members().len(), targets.entries().len());
        for (member, expected_member) in actual.members().iter().zip(targets.entries()) {
            assert_eq!(member.member(), *expected_member.member());
            assert_eq!(member.scalar().value(), expected_member.membership());
            let scope = crate::ConflictMember::SwitchTarget {
                target: member.member(),
            };
            assert_eq!(
                member.conflict(),
                expected
                    .conflicts
                    .iter()
                    .find(|conflict| conflict.member() == Some(scope))
            );
        }
        drop(actual);
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_target_witness_refutes_automatic_exclusion() {
        use super::super::assessed_claims::AssessedClaims;
        let claims = [
            target_claim_with(
                &[7],
                "observed",
                false,
                SourceClass::DynamicObservation,
                crate::SetExtent::Open,
            ),
            target_claim_with(
                &[9],
                "debug",
                false,
                SourceClass::DebugInformation,
                crate::SetExtent::Closed,
            ),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let policy = crate::Policy::default();
        let inputs = [InputIdentity::of_content(b"image")];
        let assessed =
            AssessedClaims::collect(unique, &policy, &inputs, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected =
            super::super::call_target_resolver::resolve_call_targets(group.fact(), group.entries());
        let super::super::effective_value::EffectiveValue::CallTargets { targets } =
            &expected.value
        else {
            panic!("expected call targets");
        };
        let actual = group.call_targets(&mut || Ok::<_, Stop>(())).unwrap();
        {
            let scoped_value = actual.wire_value();
            let projection =
                super::super::effective_value_projection::EffectiveValueProjection::CallTargets(
                    &scoped_value,
                );
            wire_test_support::assert_root(
                &projection,
                &serde_json::to_value(&expected.value).unwrap(),
            );
        }
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            expected.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual.closed_by(), targets.closed_by());
        assert_eq!(actual.members().len(), targets.entries().len());
        for (member, expected_member) in actual.members().iter().zip(targets.entries()) {
            assert_eq!(member.member(), *expected_member.member());
            assert_eq!(member.scalar().value(), expected_member.membership());
            let scope = crate::ConflictMember::CallTarget {
                target: member.member(),
            };
            assert_eq!(
                member.conflict(),
                expected
                    .conflicts
                    .iter()
                    .find(|conflict| conflict.member() == Some(scope))
            );
        }
    }

    #[test]
    fn ordered_claims_preserve_first_identity_and_maximum_status() {
        let first = claim(1);
        let second = claim(2);
        let claims = [
            second.clone(),
            first.clone(),
            second.clone().retracted(),
            first,
        ];
        let mut expected = BTreeMap::new();
        for claim in &claims {
            let entry = expected
                .entry(claim.id())
                .or_insert((claim, claim.status()));
            entry.1 = entry.1.max(claim.status());
        }
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(13).unwrap();
        let collected = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        assert_eq!(
            collected.entries(),
            expected.into_values().collect::<Vec<_>>()
        );
        assert!(memory.retained_bytes() > 13);
        drop(collected);
        assert_eq!(memory.retained_bytes(), 13);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checkpoint_during_merge_returns_original_stop_and_releases_both_buffers() {
        let claims = [claim(3), claim(2), claim(1), claim(0)];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(13).unwrap();
        let mut checkpoints = 0;
        let outcome = UniqueClaims::collect(&claims, &memory, &mut || {
            checkpoints += 1;
            if checkpoints == 8 {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            outcome,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), 13);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn second_buffer_refusal_keeps_the_original_sibling_and_exact_cause() {
        use precision_resource_bounds::ResourceBound;

        let claims = [claim(1), claim(2)];
        let frame = size_of::<UniqueClaims<'_, '_, '_, ResourceBounds>>() as u64;
        let buffer = (claims.len() * size_of::<(&Claim, crate::ClaimStatus)>()) as u64;
        let sibling_bytes = size_of::<u64>() as u64;
        let scratch_frame = (size_of::<Vec<(&Claim, crate::ClaimStatus)>>()
            + size_of::<[precision_resource_bounds::MemoryReservation<'_, '_, ResourceBounds>; 2]>(
            )
            + size_of::<[usize; 6]>()
            + size_of::<u64>()) as u64;
        let attempted = sibling_bytes + frame + scratch_frame + 2 * buffer;
        let limit = attempted - 1;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let outcome = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(()));
        assert!(matches!(
            outcome,
            Err(ResolutionAdmissionError::Stopped(Stop::Resource(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: actual_limit,
                    attempted: actual_attempted,
                }
            ))) if actual_limit == limit && actual_attempted == attempted
        ));
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn fact_groups_match_the_original_order_and_assessment() {
        use super::super::assessed_claim::AssessedClaim;
        use super::super::assessed_claims::AssessedClaims;
        use crate::Policy;

        let first = claim(1);
        let second = claim(2);
        let claims = [second.clone(), first.clone(), second.retracted(), first];
        let policy = Policy::default();
        let analysed = [InputIdentity::of_content(b"image")];
        let mut unique = BTreeMap::new();
        for claim in &claims {
            let entry = unique.entry(claim.id()).or_insert((claim, claim.status()));
            entry.1 = entry.1.max(claim.status());
        }
        let mut expected = BTreeMap::<_, Vec<_>>::new();
        for (claim, status) in unique.into_values() {
            expected.entry(claim.content().fact()).or_default().push(
                AssessedClaim::builder()
                    .claim(claim)
                    .status(status)
                    .policy(&policy)
                    .analysed(&analysed)
                    .build(),
            );
        }
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(13).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(())).unwrap();
        let mut cursor = 0;
        for (fact, oracle) in expected {
            let (actual_fact, actual) = assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            assert_eq!(actual_fact, fact);
            assert_eq!(actual.entries().len(), oracle.len());
            let precedence =
                super::super::claim_precedence::ClaimPrecedence::collect(actual.entries());
            let expected_suppressed = precedence.suppressed(None);
            let suppressed = actual.suppressed(None, &mut || Ok::<_, Stop>(())).unwrap();
            for entry in actual.entries() {
                assert_eq!(
                    actual
                        .member_scope(entry.claim.id(), &mut || Ok::<_, Stop>(()))
                        .unwrap(),
                    precedence.member_scope(entry.claim.id())
                );
                assert_eq!(
                    suppressed
                        .contains(entry.claim.id(), &mut || Ok::<_, Stop>(()))
                        .unwrap(),
                    expected_suppressed.contains(&entry.claim.id()),
                );
            }
            assert!(matches!(
                actual.member_scope(actual.entries()[0].claim.id(), &mut || Err(
                    Stop::Checkpoint
                )),
                Err(Stop::Checkpoint)
            ));
            drop(suppressed);
            for (actual, oracle) in actual.entries().iter().zip(oracle) {
                assert!(std::ptr::eq(actual.claim, oracle.claim));
                assert_eq!(actual.assessment, oracle.assessment);
                assert_eq!(actual.ranked_evidence, oracle.ranked_evidence);
            }
        }
        assert!(
            assessed
                .next_group(&mut cursor, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .is_none()
        );
        drop(assessed);
        assert_eq!(memory.retained_bytes(), 13);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn assessment_stops_during_the_analysed_input_scan() {
        use super::super::assessed_claim::AssessedClaim;

        let claim = claim(1);
        let analysed = [
            InputIdentity::of_content(b"other"),
            InputIdentity::of_content(b"image"),
        ];
        let mut checkpoints = 0;
        let outcome = AssessedClaim::checked(
            &claim,
            claim.status(),
            &crate::Policy::default(),
            &analysed,
            &mut || {
                checkpoints += 1;
                if checkpoints == 2 {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(outcome, Err(Stop::Checkpoint)));
        assert_eq!(checkpoints, 2);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn checked_precedence_matches_human_decision_chain() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::claim_precedence::ClaimPrecedence;
        let original = human_name("original", None);
        let middle = human_name("middle", Some(original.id()));
        let latest = human_name("latest", Some(middle.id()));
        let claims = [middle, original, latest];
        let policy = crate::Policy::default();
        let analysed = [InputIdentity::of_content(b"image")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(())).unwrap();
        let mut stopped_cursor = 0;
        let mut group_checks = 0;
        let stopped_group = assessed.next_group(&mut stopped_cursor, &mut || {
            group_checks += 1;
            if group_checks == 2 {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            stopped_group,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(stopped_cursor, 0);
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let expected = ClaimPrecedence::collect(group.entries()).suppressed(None);
        let actual = group.suppressed(None, &mut || Ok::<_, Stop>(())).unwrap();
        assert_eq!(expected.len(), 2);
        for entry in group.entries() {
            assert_eq!(
                actual
                    .contains(entry.claim.id(), &mut || Ok::<_, Stop>(()))
                    .unwrap(),
                expected.contains(&entry.claim.id())
            );
        }
        drop(actual);
        let retained = memory.retained_bytes();
        let mut checks = 0;
        let stopped = group.suppressed(None, &mut || {
            checks += 1;
            if checks == 40 {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            stopped,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), retained);

        let mut original =
            super::super::value_claims::ValueClaims::collect(group.entries(), |claim| match claim
                .content()
                .value()
            {
                FactValue::Name { name, .. } => Some(name),
                _ => None,
            });
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        assert_eq!(
            checked.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(checked.proposals().len(), original.proposals.len());
        for (actual, expected) in checked.proposals().iter().zip(&original.proposals) {
            assert_eq!(actual.claim, expected.claim);
            assert_eq!(actual.value, expected.value);
            assert_eq!(actual.rank, expected.rank);
            assert_eq!(actual.evidence, expected.evidence);
        }
        let expected_contest = super::super::value_contest::ValueContest::decide(
            &original.proposals,
            &mut original.standings,
        );
        let contest = checked
            .contest(
                &mut |left, right, _| Ok::<_, Stop>(left.cmp(right)),
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let expected: Vec<_> = expected_contest
            .contenders
            .iter()
            .flat_map(|(value, claims)| claims.iter().map(move |claim| (*value, *claim)))
            .collect();
        let actual = contest_pairs(&contest);
        assert_eq!(actual, expected);
        assert_eq!(contest.pinned(), expected_contest.pinned);
        assert_eq!(
            contest.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
        drop(contest);
        assert_eq!(memory.retained_bytes(), retained);
        let failed = group.value_claims::<Stop, crate::SymbolName>(
            &mut |_, _| Err(Stop::Checkpoint),
            &mut || Ok::<_, Stop>(()),
        );
        assert!(matches!(
            failed,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), retained);
    }

    #[test]
    fn checked_contest_preserves_pinned_ties_and_claim_order() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::value_claims::ValueClaims;
        use super::super::value_contest::ValueContest;
        let claims = [human_name("second", None), human_name("first", None)];
        let policy = crate::Policy::default();
        let analysed = [InputIdentity::of_content(b"image")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let mut original =
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::Name { name, .. } => Some(name),
                _ => None,
            });
        let expected = ValueContest::decide(&original.proposals, &mut original.standings);
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let contest = checked
            .contest(
                &mut |left, right, _| Ok::<_, Stop>(left.cmp(right)),
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let expected_pairs: Vec<_> = expected
            .contenders
            .iter()
            .flat_map(|(value, ids)| ids.iter().map(move |id| (*value, *id)))
            .collect();
        let actual_pairs = contest_pairs(&contest);
        assert_eq!(actual_pairs, expected_pairs);
        assert_eq!(contest.pinned(), expected.pinned);
        assert!(!contest.refuted());
        let mut stopped_cursor = 0;
        assert!(matches!(
            contest.next_contender(&mut stopped_cursor, &mut || Err("stop")),
            Err("stop")
        ));
        assert_eq!(stopped_cursor, 0);
        assert_eq!(
            contest.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
        drop(contest);
        let retained = memory.retained_bytes();
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let stopped = checked.contest(&mut |_, _, _| Err(Stop::Checkpoint), &mut || {
            Ok::<_, Stop>(())
        });
        assert!(matches!(
            stopped,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), retained);
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let contest = checked
            .constrained_contest(
                &mut |_, _| Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint)),
                &mut |left, right, _| Ok::<_, Stop>(left.cmp(right)),
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        assert!(contest.pinned());
        assert!(!contest.refuted());
    }

    #[test]
    fn checked_constraint_refutes_the_same_automatic_proposals() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::value_claims::ValueClaims;
        use super::super::value_contest::ValueContest;
        let claims = [
            name_claim("first", SourceClass::DebugInformation, None),
            name_claim("second", SourceClass::DebugInformation, None),
        ];
        let policy = crate::Policy::default();
        let analysed = [InputIdentity::of_content(b"image")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let mut original =
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::Name { name, .. } => Some(name),
                _ => None,
            });
        let (expected, refuted) = ValueContest::decide_constrained(
            &original.proposals,
            &mut original.standings,
            |name| name.as_str() == "second",
        );
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let contest = checked
            .constrained_contest(
                &mut |name, _| Ok::<_, ResolutionAdmissionError<Stop>>(name.as_str() == "second"),
                &mut |left, right, _| Ok::<_, Stop>(left.cmp(right)),
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let expected_pairs: Vec<_> = expected
            .contenders
            .iter()
            .flat_map(|(value, ids)| ids.iter().map(move |id| (*value, *id)))
            .collect();
        let actual_pairs = contest_pairs(&contest);
        assert_eq!(actual_pairs, expected_pairs);
        assert_eq!(contest.refuted(), refuted);
        assert_eq!(
            contest.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
        drop(contest);
        let refuting = crate::SymbolName::new("first").unwrap();
        let mut original =
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::Name { name, .. } => Some(name),
                _ => None,
            });
        let (expected, refuted) = ValueContest::decide_refutable(
            &original.proposals,
            &mut original.standings,
            Some(&refuting),
        );
        let checked = group
            .value_claims(
                &mut |claim, _| {
                    Ok::<_, Stop>(match claim.content().value() {
                        FactValue::Name { name, .. } => Some(name),
                        _ => None,
                    })
                },
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let contest = checked
            .refutable_contest(
                Some(&refuting),
                &mut |left, right, _| Ok::<_, Stop>(left.cmp(right)),
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let expected_pairs: Vec<_> = expected
            .contenders
            .iter()
            .flat_map(|(value, ids)| ids.iter().map(move |id| (*value, *id)))
            .collect();
        assert_eq!(contest_pairs(&contest), expected_pairs);
        assert_eq!(contest.refuted(), refuted);
        assert_eq!(
            contest.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn checked_return_scalar_matches_existing_refutation_and_pin_behavior() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::no_return_resolver::resolve_no_return;
        use crate::{EffectiveValue, ReturnBehavior};

        let cases = [
            vec![return_claim(
                SourceClass::DynamicObservation,
                ReturnBehavior::DoesNotReturn,
            )],
            vec![return_claim(
                SourceClass::DebugInformation,
                ReturnBehavior::DoesNotReturn,
            )],
            vec![
                return_claim(SourceClass::DebugInformation, ReturnBehavior::DoesNotReturn),
                return_claim(SourceClass::BinaryDerivedProof, ReturnBehavior::Returns),
            ],
            vec![
                return_claim(SourceClass::HumanDecision, ReturnBehavior::DoesNotReturn),
                return_claim(SourceClass::HumanDecision, ReturnBehavior::Returns),
                return_claim(
                    SourceClass::DynamicObservation,
                    ReturnBehavior::DoesNotReturn,
                ),
            ],
        ];
        for claims in cases {
            let policy = crate::Policy::default();
            let analysed = [InputIdentity::of_content(b"image")];
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
            let unique =
                UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
            let assessed =
                AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(()))
                    .unwrap();
            let (fact, group) = assessed
                .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            let expected = resolve_no_return(fact, group.entries());
            assert!(expected.conflicts.len() <= 1);
            let EffectiveValue::NoReturn { behavior } = &expected.value else {
                panic!("return value")
            };
            let actual = group.no_return(&mut || Ok::<_, Stop>(())).unwrap();
            assert_eq!(actual.scalar().value(), behavior);
            wire_test_support::assert_root(
                &actual,
                &serde_json::to_value(&expected.value).unwrap(),
            );
            assert_eq!(
                actual
                    .scalar()
                    .contest()
                    .standings()
                    .iter()
                    .collect::<Vec<_>>(),
                expected.standings.iter().collect::<Vec<_>>()
            );
            assert_eq!(actual.conflict(), expected.conflicts.first());
            drop(actual);
            let retained = memory.retained_bytes();
            let mut total = 0;
            let completed = group
                .no_return(&mut || {
                    total += 1;
                    Ok::<_, Stop>(())
                })
                .unwrap();
            drop(completed);
            assert_eq!(memory.retained_bytes(), retained);
            for stop_at in 1..=total {
                let mut reached = 0;
                let stopped = group.no_return(&mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                });
                assert!(matches!(
                    stopped,
                    Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
                ));
                assert_eq!(reached, stop_at);
                assert_eq!(memory.retained_bytes(), retained);
            }
            drop(group);
            drop(assessed);
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn checked_switch_layout_matches_existing_ties_and_pins() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::switch_resolver::resolve_switch_layout;
        use crate::{EffectiveValue, SwitchEntryEncoding};

        let absolute = SwitchEntryEncoding::Absolute {};
        let relative = SwitchEntryEncoding::Relative {
            base: StageAddress::RuntimeImage(VirtualAddress::new(0x3000)),
        };
        let cases = [
            vec![switch_claim(SourceClass::BinaryDerivedProof, absolute)],
            vec![
                switch_claim(SourceClass::BinaryDerivedProof, absolute),
                switch_claim(SourceClass::BinaryDerivedProof, relative),
            ],
            vec![
                switch_claim(SourceClass::HumanDecision, absolute),
                switch_claim(SourceClass::BinaryDerivedProof, relative),
            ],
        ];
        for claims in cases {
            let policy = crate::Policy::default();
            let analysed = [InputIdentity::of_content(b"image")];
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
            let unique =
                UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
            let assessed =
                AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(()))
                    .unwrap();
            let (fact, group) = assessed
                .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
                .unwrap()
                .unwrap();
            let expected = resolve_switch_layout(fact, group.entries());
            assert!(expected.conflicts.len() <= 1);
            let EffectiveValue::SwitchLayout { layout } = &expected.value else {
                panic!("switch layout")
            };
            let actual = group.switch_layout(&mut || Ok::<_, Stop>(())).unwrap();
            assert_eq!(actual.scalar().value(), layout);
            wire_test_support::assert_root(
                &actual,
                &serde_json::to_value(&expected.value).unwrap(),
            );
            assert_eq!(
                actual
                    .scalar()
                    .contest()
                    .standings()
                    .iter()
                    .collect::<Vec<_>>(),
                expected.standings.iter().collect::<Vec<_>>()
            );
            assert_eq!(actual.conflict(), expected.conflicts.first());
            drop(actual);
            let retained = memory.retained_bytes();
            let mut total = 0;
            let completed = group
                .switch_layout(&mut || {
                    total += 1;
                    Ok::<_, Stop>(())
                })
                .unwrap();
            drop(completed);
            assert_eq!(memory.retained_bytes(), retained);
            for stop_at in 1..=total {
                let mut reached = 0;
                let stopped = group.switch_layout(&mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                });
                assert!(matches!(
                    stopped,
                    Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
                ));
                assert_eq!(reached, stop_at);
                assert_eq!(memory.retained_bytes(), retained);
            }
            drop(group);
            drop(assessed);
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn checked_boundary_contest_preserves_variable_range_order_and_standings() {
        use super::super::assessed_claims::AssessedClaims;
        use super::super::value_claims::ValueClaims;
        use super::super::value_contest::ValueContest;
        let claims = [boundary_claim(0x4000), boundary_claim(0x5000)];
        let policy = crate::Policy::default();
        let analysed = [InputIdentity::of_content(b"image")];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let unique = UniqueClaims::collect(&claims, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let assessed =
            AssessedClaims::collect(unique, &policy, &analysed, &mut || Ok::<_, Stop>(())).unwrap();
        let (_, group) = assessed
            .next_group(&mut 0, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .unwrap();
        let mut original =
            ValueClaims::collect(group.entries(), |claim| match claim.content().value() {
                FactValue::FunctionBoundaries { body } => Some(body),
                _ => None,
            });
        let expected = ValueContest::decide(&original.proposals, &mut original.standings);
        let actual = group.boundaries_contest(&mut || Ok::<_, Stop>(())).unwrap();
        let expected_pairs: Vec<_> = expected
            .contenders
            .iter()
            .flat_map(|(value, ids)| ids.iter().map(move |id| (*value, *id)))
            .collect();
        let mut actual_pairs = Vec::new();
        let mut cursor = 0;
        while let Some(proposal) = actual
            .next_contender(&mut cursor, &mut || Ok::<_, Stop>(()))
            .unwrap()
        {
            actual_pairs.push((proposal.value, proposal.claim));
        }
        assert_eq!(actual_pairs, expected_pairs);
        assert_eq!(
            actual.standings().iter().collect::<Vec<_>>(),
            original.standings.iter().collect::<Vec<_>>()
        );
        drop(actual);
        let expected_fact =
            super::super::boundary_resolver::resolve_boundaries(group.fact(), group.entries());
        let actual_fact = group.boundaries(&mut || Ok::<_, Stop>(())).unwrap();
        wire_test_support::assert_root(
            &actual_fact,
            &serde_json::to_value(&expected_fact.value).unwrap(),
        );
        let super::super::effective_value::EffectiveValue::FunctionBoundaries { body } =
            &expected_fact.value
        else {
            panic!("expected function boundaries");
        };
        assert_eq!(actual_fact.scalar().value(), body);
        assert_eq!(
            actual_fact
                .scalar()
                .contest()
                .standings()
                .iter()
                .collect::<Vec<_>>(),
            expected_fact.standings.iter().collect::<Vec<_>>()
        );
        assert_eq!(actual_fact.conflict(), expected_fact.conflicts.first());
        drop(actual_fact);
        let retained = memory.retained_bytes();
        let mut total = 0;
        let completed = group
            .boundaries(&mut || {
                total += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        drop(completed);
        assert_eq!(memory.retained_bytes(), retained);
        for stop_at in 1..=total {
            let mut reached = 0;
            let stopped = group.boundaries(&mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(reached, stop_at);
            assert_eq!(memory.retained_bytes(), retained);
        }
        drop(group);
        drop(assessed);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
