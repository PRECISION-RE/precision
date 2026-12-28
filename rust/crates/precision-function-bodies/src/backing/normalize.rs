use precision_binary_model::{
    ByteCount, ElementCount, FileOffset, StageAddress, StageRange, VirtualAddress,
};
use precision_claims::FunctionBody;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBound;

use super::FunctionBodyBacking;
use crate::FunctionBodyContentError;
use crate::traversal::BYTE_CHUNK_SIZE;

pub(crate) fn normalize<'data>(
    body: &FunctionBody,
    backing: &[FunctionBodyBacking<'data>],
    budget: &mut PassBudget<'_>,
) -> Result<Vec<FunctionBodyBacking<'data>>, FunctionBodyContentError> {
    let storage = backing
        .len()
        .checked_mul(size_of::<FunctionBodyBacking<'data>>())
        .ok_or(FunctionBodyContentError::StorageSize {
            elements: ElementCount::new(backing.len() as u64),
            item_size: ByteCount::new(size_of::<FunctionBodyBacking<'data>>() as u64),
        })?;
    budget.charge_storage::<Vec<FunctionBodyBacking<'data>>>(storage)?;
    let mut sorted = backing.to_vec();
    let mut total = 0_u64;
    for piece in &sorted {
        budget.checkpoint()?;
        if piece.range.stage() != body.stage() {
            return Err(FunctionBodyContentError::Stage {
                range: piece.range,
                actual: piece.range.stage(),
                expected: body.stage(),
            });
        }
        if piece.range.length() != piece.bytes.len() as u64 {
            return Err(FunctionBodyContentError::Length {
                range: piece.range,
                actual: ByteCount::new(piece.bytes.len() as u64),
            });
        }
        total = total
            .checked_add(piece.range.length())
            .ok_or(FunctionBodyContentError::TotalSize { range: piece.range })?;
    }
    budget
        .context()
        .check_bound(ResourceBound::InputSize, total)?;
    sorted.sort_unstable_by_key(|piece| (piece.range.start(), piece.range.end_exclusive()));
    budget.charge_storage::<Vec<FunctionBodyBacking<'data>>>(0)?;
    let mut normalized: Vec<FunctionBodyBacking<'data>> = Vec::new();
    for piece in sorted {
        budget.checkpoint()?;
        if piece.range.length() == 0 {
            continue;
        }
        let start = piece.range.start().get();
        let end = piece.range.end_exclusive();
        let first = normalized.partition_point(|other| other.range.end_exclusive() <= start);
        for other in normalized
            .iter()
            .skip(first)
            .take_while(|other| other.range.start().get() < end)
        {
            budget.checkpoint()?;
            let intersection_start = start.max(other.range.start().get());
            let intersection_end = end.min(other.range.end_exclusive());
            let left = portion(piece, intersection_start, intersection_end)?;
            let right = portion(*other, intersection_start, intersection_end)?;
            for (left, right) in left
                .chunks(BYTE_CHUNK_SIZE)
                .zip(right.chunks(BYTE_CHUNK_SIZE))
            {
                budget.checkpoint()?;
                if left != right {
                    return Err(FunctionBodyContentError::Conflict {
                        start: at(piece.range.start(), intersection_start),
                    });
                }
            }
        }
        let from = normalized
            .last()
            .map_or(start, |other| start.max(other.range.end_exclusive()));
        if from >= end {
            continue;
        }
        let bytes = portion(piece, from, end)?;
        let range = StageRange::new(at(piece.range.start(), from), end - from)?;
        budget.charge_storage::<FunctionBodyBacking<'data>>(0)?;
        normalized.push(
            FunctionBodyBacking::builder()
                .range(range)
                .bytes(bytes)
                .build(),
        );
    }
    if normalized.is_empty() {
        return Err(FunctionBodyContentError::Coverage);
    }
    let range_storage = normalized
        .len()
        .checked_mul(size_of::<StageRange>())
        .ok_or(FunctionBodyContentError::StorageSize {
            elements: ElementCount::new(normalized.len() as u64),
            item_size: ByteCount::new(size_of::<StageRange>() as u64),
        })?;
    budget.charge_storage::<Vec<StageRange>>(range_storage)?;
    budget.charge_storage::<Vec<StageRange>>(range_storage)?;
    let actual = FunctionBody::new(normalized.iter().map(|piece| piece.range).collect())?;
    if &actual != body {
        return Err(FunctionBodyContentError::Coverage);
    }
    budget.checkpoint()?;
    Ok(normalized)
}

fn at(stage: StageAddress, position: u64) -> StageAddress {
    match stage {
        StageAddress::FileImage(_) => StageAddress::FileImage(FileOffset::new(position)),
        StageAddress::RuntimeImage(_) => StageAddress::RuntimeImage(VirtualAddress::new(position)),
    }
}

fn portion(
    piece: FunctionBodyBacking<'_>,
    start: u64,
    end: u64,
) -> Result<&[u8], FunctionBodyContentError> {
    let error = || FunctionBodyContentError::HostSpan {
        start: at(piece.range.start(), start),
        size: ByteCount::new(end - start),
    };
    let from = usize::try_from(start - piece.range.start().get()).map_err(|_| error())?;
    let to = usize::try_from(end - piece.range.start().get()).map_err(|_| error())?;
    piece.bytes.get(from..to).ok_or_else(error)
}
