use precision_binary_model::{AddressError, FileOffset, StageAddress, StageRange, VirtualAddress};
use precision_function_bodies::FunctionBodyBacking;
use precision_pass_host::PassBudget;

use super::{LoadedBodyContentError, LoadedBodyContentInput};

pub(super) fn complete<'loaded>(
    input: &LoadedBodyContentInput<'loaded, '_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<FunctionBodyBacking<'loaded>>, LoadedBodyContentError> {
    budget.charge_storage::<Vec<FunctionBodyBacking<'loaded>>>(0)?;
    let mut backing = Vec::new();
    for range in input.body.ranges() {
        budget.checkpoint()?;
        match range.start() {
            StageAddress::FileImage(_) => {
                let bytes = file_bytes(input.loaded.bytes(), *range)?;
                budget.charge::<FunctionBodyBacking<'loaded>>(0)?;
                backing.push(
                    FunctionBodyBacking::builder()
                        .range(*range)
                        .bytes(bytes)
                        .build(),
                );
            }
            StageAddress::RuntimeImage(_) => {
                let mut position = range.start().get();
                while position < range.end_exclusive() {
                    budget.checkpoint()?;
                    let address = VirtualAddress::new(position);
                    let mut selected = None;
                    for segment in input.loaded.image().mapping().segments() {
                        budget.checkpoint()?;
                        if segment.runtime().contains(address) {
                            selected = Some(segment);
                            break;
                        }
                    }
                    let segment = selected.ok_or(LoadedBodyContentError::Unmapped {
                        address: StageAddress::RuntimeImage(address),
                    })?;
                    let end = range.end_exclusive().min(segment.runtime().end_exclusive());
                    let length = end - position;
                    let file_start = segment.file().start().get();
                    let distance = position - segment.runtime().start().get();
                    let offset =
                        file_start
                            .checked_add(distance)
                            .ok_or(AddressError::RangeEndOverflow {
                                start: file_start,
                                length: distance,
                            })?;
                    let file =
                        StageRange::new(StageAddress::FileImage(FileOffset::new(offset)), length)?;
                    let bytes = file_bytes(input.loaded.bytes(), file)?;
                    let runtime = StageRange::new(StageAddress::RuntimeImage(address), length)?;
                    budget.charge::<FunctionBodyBacking<'loaded>>(0)?;
                    backing.push(
                        FunctionBodyBacking::builder()
                            .range(runtime)
                            .bytes(bytes)
                            .build(),
                    );
                    position = end;
                }
            }
        }
    }
    Ok(backing)
}

fn file_bytes(bytes: &[u8], range: StageRange) -> Result<&[u8], LoadedBodyContentError> {
    let start = usize::try_from(range.start().get())
        .map_err(|_| LoadedBodyContentError::HostRange { range })?;
    let end = usize::try_from(range.end_exclusive())
        .map_err(|_| LoadedBodyContentError::HostRange { range })?;
    bytes
        .get(start..end)
        .ok_or(LoadedBodyContentError::Truncated { range })
}
