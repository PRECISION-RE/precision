use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_claim::{AssessedClaim, Assessment};
use super::assessed_group::AssessedGroup;
use super::checked_entry_count::checked_increment;
use super::claim_standing::ClaimStanding;
use super::comment_entry::CommentEntry;
use super::comment_group::CommentGroup;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_claim_standings::ScopedClaimStandings;
use super::scoped_text::ScopedText;
use crate::{FactValue, SourceClass};

/// Comment groups and standings retained under the original account.
pub(super) struct ScopedCommentResolution<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    groups: Vec<CommentGroup>,
    standings: ScopedClaimStandings<'memory, 'resources, A>,
    _texts: Vec<MemoryReservation<'memory, 'resources, A>>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedCommentResolution<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedCommentResolution")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedCommentResolution<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection =
            super::effective_value_projection::EffectiveValueProjection::Comments(&self.groups);
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedCommentResolution<'memory, 'resources, A>
{
    /// Builds ordered comments without detaching their admitted text backing.
    #[expect(
        clippy::indexing_slicing,
        reason = "an entry position of the group, or a position among the collected descriptors"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn resolve<E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame_bytes =
            size_of::<Self>() - size_of::<ScopedClaimStandings<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(
                (size_of::<Vec<(crate::policies::Rank, SourceClass, usize)>>()
                    + size_of::<Vec<CommentEntry>>()
                    + size_of::<Option<(&AssessedClaim<'_>, &crate::CommentText)>>()
                    + size_of::<Option<(crate::EvidenceClass, crate::ClaimId)>>()
                    + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut live_count = 0;
        let mut source_count = 0;
        for (index, entry) in group.entries().iter().enumerate() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if !matches!(entry.assessment, Assessment::Live(_))
                || !matches!(entry.claim.content().value(), FactValue::Comment { .. })
            {
                continue;
            }
            live_count = checked_increment(live_count, memory)?;
            let source = entry.claim.content().source();
            let mut seen = false;
            for previous in &group.entries()[..index] {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if matches!(previous.assessment, Assessment::Live(_))
                    && matches!(previous.claim.content().value(), FactValue::Comment { .. })
                    && previous.claim.content().source() == source
                {
                    seen = true;
                    break;
                }
            }
            if !seen {
                source_count = checked_increment(source_count, memory)?;
            }
        }
        let mut reservation = memory.empty_reservation();
        let descriptor_bytes = memory
            .checked_product(
                source_count as u64,
                size_of::<(crate::policies::Rank, SourceClass, usize)>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let descriptor_reservation = memory
            .reserve(descriptor_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut descriptors = Vec::new();
        descriptors
            .try_reserve_exact(source_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut standings = ScopedClaimStandings::new(group.entries().len(), memory, checkpoint)?;
        for entry in group.entries() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let Assessment::Live(rank) = entry.assessment else {
                if let Some(standing) = entry.assessment.standing_out_of_play() {
                    standings = standings.insert(entry.claim.id(), standing, checkpoint)?;
                }
                continue;
            };
            if !matches!(entry.claim.content().value(), FactValue::Comment { .. }) {
                standings =
                    standings.insert(entry.claim.id(), ClaimStanding::Unranked, checkpoint)?;
                continue;
            }
            standings = standings.insert(entry.claim.id(), ClaimStanding::Effective, checkpoint)?;
            let source = entry.claim.content().source();
            let mut found = None;
            for (index, (_, existing, _)) in descriptors.iter().enumerate() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if *existing == source {
                    found = Some(index);
                    break;
                }
            }
            if let Some(index) = found {
                let descriptor: &mut (crate::policies::Rank, SourceClass, usize) =
                    &mut descriptors[index];
                descriptor.0 = descriptor.0.min(rank);
                descriptor.2 = checked_increment(descriptor.2, memory)?;
            } else {
                descriptors.push((rank, source, 1));
            }
        }
        for index in 1..descriptors.len() {
            let mut position = index;
            while position > 0 {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if (descriptors[position - 1].0, descriptors[position - 1].1)
                    <= (descriptors[position].0, descriptors[position].1)
                {
                    break;
                }
                descriptors.swap(position - 1, position);
                position -= 1;
            }
        }
        let group_bytes = memory
            .checked_product(source_count as u64, size_of::<CommentGroup>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(group_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let guard_bytes = memory
            .checked_product(
                live_count as u64,
                size_of::<MemoryReservation<'_, '_, A>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(guard_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut groups = Vec::new();
        groups
            .try_reserve_exact(source_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut texts = Vec::new();
        texts
            .try_reserve_exact(live_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for (_, source, count) in descriptors {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let bytes = memory
                .checked_product(count as u64, size_of::<CommentEntry>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            reservation
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut entries = Vec::new();
            entries
                .try_reserve_exact(count)
                .map_err(ResolutionAdmissionError::Allocation)?;
            let mut previous = None;
            for _ in 0..count {
                let mut selected: Option<(&AssessedClaim<'_>, &crate::CommentText)> = None;
                for entry in group.entries() {
                    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                    if !matches!(entry.assessment, Assessment::Live(_))
                        || entry.claim.content().source() != source
                    {
                        continue;
                    }
                    let FactValue::Comment { text } = entry.claim.content().value() else {
                        continue;
                    };
                    let key = (entry.claim.content().evidence(), entry.claim.id());
                    if previous.is_some_and(|previous| key <= previous) {
                        continue;
                    }
                    if selected.is_none_or(|(candidate, _)| {
                        key < (candidate.claim.content().evidence(), candidate.claim.id())
                    }) {
                        selected = Some((entry, text));
                    }
                }
                let Some((entry, text)) = selected else {
                    return Err(ResolutionAdmissionError::CommentSelectionMismatch {
                        source_class: source,
                        expected: count,
                        actual: entries.len(),
                    });
                };
                previous = Some((entry.claim.content().evidence(), entry.claim.id()));
                let text = ScopedText::copy(text, memory, checkpoint)?;
                let (text, backing, text_frame) = text.into_parts();
                entries.push(
                    CommentEntry::builder()
                        .claim(entry.claim.id())
                        .text(text)
                        .evidence(entry.claim.content().evidence())
                        .build(),
                );
                texts.push(backing);
                drop(text_frame);
            }
            groups.push(
                CommentGroup::builder()
                    .source(source)
                    .entries(entries)
                    .build(),
            );
        }
        drop(descriptor_reservation);
        drop(scratch);
        Ok(Self {
            groups,
            standings,
            _texts: texts,
            _reservation: reservation,
            _frame: frame,
        })
    }

    /// Ordered comments with their original backing reservations.
    #[cfg(test)]
    pub(super) fn groups(&self) -> &[CommentGroup] {
        &self.groups
    }

    /// Claim standings for this comment slot.
    pub(super) fn standings(&self) -> &super::claim_standings::ClaimStandings {
        self.standings.standings()
    }
}
