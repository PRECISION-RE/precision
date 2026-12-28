use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::assessed_claim::{AssessedClaim, Assessment};
use super::checked_entry_count::checked_increment;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::suppressed_claims::SuppressedClaims;
use crate::{ClaimId, ConflictMember};

/// Computes incoming-component suppression with explicitly admitted graph scratch.
#[expect(
    clippy::indexing_slicing,
    reason = "arrays of one entry per node, one more for the offsets, indexed by nodes and counted edges"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
pub(super) fn suppressed<'memory, 'resources, A, E>(
    assessed: &[AssessedClaim<'_>],
    scope: Option<ConflictMember>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<SuppressedClaims<'memory, 'resources, A>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let _scratch_frame = memory
        .reserve(
            (size_of::<[Vec<usize>; 7]>()
                + size_of::<[Vec<u8>; 2]>()
                + size_of::<Vec<(usize, usize)>>()
                + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
        )
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut scratch_reservation = memory.empty_reservation();
    let nodes = assessed.len();
    let offset_count = checked_increment(nodes, memory)?;
    let mut offsets =
        allocate::<usize, _, _>(offset_count, memory, &mut scratch_reservation, checkpoint)?;
    let mut reverse_counts =
        allocate::<usize, _, _>(offset_count, memory, &mut scratch_reservation, checkpoint)?;
    for _ in 0..offset_count {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        reverse_counts.push(0);
    }
    offsets.push(0);
    let mut edge_count = 0usize;
    for entry in assessed {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if matches!(entry.assessment, Assessment::Live(_))
            && let Some(decision) = entry.claim.content().decision()
            && (decision.member().is_none() || decision.member() == scope)
        {
            for identity in decision.predecessors() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if let Some(target) = find_live(assessed, *identity, checkpoint)? {
                    edge_count = checked_increment(edge_count, memory)?;
                    reverse_counts[target + 1] += 1;
                }
            }
        }
        offsets.push(edge_count);
    }
    let mut edges =
        allocate::<usize, _, _>(edge_count, memory, &mut scratch_reservation, checkpoint)?;
    for entry in assessed {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if matches!(entry.assessment, Assessment::Live(_))
            && let Some(decision) = entry.claim.content().decision()
            && (decision.member().is_none() || decision.member() == scope)
        {
            for identity in decision.predecessors() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if let Some(target) = find_live(assessed, *identity, checkpoint)? {
                    edges.push(target);
                }
            }
        }
    }
    for index in 1..offset_count {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        reverse_counts[index] += reverse_counts[index - 1];
    }
    let mut reverse_cursor =
        allocate::<usize, _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    let mut reverse_edges =
        allocate::<usize, _, _>(edge_count, memory, &mut scratch_reservation, checkpoint)?;
    for value in reverse_counts.iter().take(nodes) {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        reverse_cursor.push(*value);
    }
    for _ in 0..edge_count {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        reverse_edges.push(0);
    }
    for source in 0..nodes {
        for &target in &edges[offsets[source]..offsets[source + 1]] {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            reverse_edges[reverse_cursor[target]] = source;
            reverse_cursor[target] += 1;
        }
    }
    let mut visited = allocate::<u8, _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    let mut components =
        allocate::<usize, _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    let mut incoming = allocate::<u8, _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    let mut finish = allocate::<usize, _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    let mut stack =
        allocate::<(usize, usize), _, _>(nodes, memory, &mut scratch_reservation, checkpoint)?;
    for _ in 0..nodes {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        visited.push(0);
        components.push(usize::MAX);
        incoming.push(0);
    }
    for root in 0..nodes {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if visited[root] != 0 {
            continue;
        }
        visited[root] = 1;
        stack.push((root, offsets[root]));
        while let Some((node, next)) = stack.last_mut() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if *next == offsets[*node + 1] {
                finish.push(*node);
                stack.pop();
            } else {
                let target = edges[*next];
                *next += 1;
                if visited[target] == 0 {
                    visited[target] = 1;
                    stack.push((target, offsets[target]));
                }
            }
        }
    }
    let mut component = 0usize;
    for &root in finish.iter().rev() {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if components[root] != usize::MAX {
            continue;
        }
        components[root] = component;
        stack.push((root, reverse_counts[root]));
        while let Some((node, next)) = stack.last_mut() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if *next == reverse_counts[*node + 1] {
                stack.pop();
            } else {
                let target = reverse_edges[*next];
                *next += 1;
                if components[target] == usize::MAX {
                    components[target] = component;
                    stack.push((target, reverse_counts[target]));
                }
            }
        }
        component += 1;
    }
    for source in 0..nodes {
        for &target in &edges[offsets[source]..offsets[source + 1]] {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if components[source] != components[target] {
                incoming[components[target]] = 1;
            }
        }
    }
    let mut suppressed_count = 0usize;
    for index in 0..nodes {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if incoming[components[index]] != 0 {
            suppressed_count = checked_increment(suppressed_count, memory)?;
        }
    }
    memory
        .admit_entries(suppressed_count as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let frame = memory
        .reserve(size_of::<SuppressedClaims<'_, '_, A>>() as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut output_reservation = memory.empty_reservation();
    let mut output = allocate::<ClaimId, _, _>(
        suppressed_count,
        memory,
        &mut output_reservation,
        checkpoint,
    )?;
    for (index, entry) in assessed.iter().enumerate() {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if incoming[components[index]] != 0 {
            output.push(entry.claim.id());
        }
    }
    Ok(SuppressedClaims {
        identities: output,
        _reservation: output_reservation,
        _frame: frame,
    })
}

/// Allocates one exact-capacity buffer after charging its requested layout.
fn allocate<T, A, E>(
    count: usize,
    memory: &ScopedMemory<'_, A>,
    reservation: &mut MemoryReservation<'_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Vec<T>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let bytes = memory
        .checked_product(count as u64, size_of::<T>() as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    reservation
        .grow(bytes)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(ResolutionAdmissionError::Allocation)?;
    Ok(values)
}

/// Finds a live predecessor in the group's fixed-width identity order.
#[expect(
    clippy::indexing_slicing,
    reason = "the middle of a search lies below the length of what it searches"
)]
fn find_live<E: std::error::Error + 'static>(
    assessed: &[AssessedClaim<'_>],
    identity: ClaimId,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Option<usize>, ResolutionAdmissionError<E>> {
    let mut low = 0;
    let mut high = assessed.len();
    while low < high {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let middle = low + (high - low) / 2;
        match assessed[middle].claim.id().cmp(&identity) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => {
                return Ok(
                    matches!(assessed[middle].assessment, Assessment::Live(_)).then_some(middle)
                );
            }
        }
    }
    Ok(None)
}
