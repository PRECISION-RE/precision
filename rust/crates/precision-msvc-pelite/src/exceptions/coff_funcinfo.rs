use std::mem::offset_of;

use dataview::Pod;
use pelite::pe32::image::FuncInfo;
use precision_binary_model::VirtualAddress;
use precision_msvc::{MsvcExceptionError, MsvcMetadataError};
use precision_pass_host::PassBudget;

use super::funcinfo_target::FuncInfoTarget;
use super::header::read_header;
use super::maps;
use crate::error::{
    CoffWalkRefusal, FuncInfoCount, FuncInfoError, FuncInfoRecordError, FuncInfoWalkError,
};
use crate::reader::{RecordSource, SliceSource};

/// The code addresses that the `FuncInfo` table at `start` of `bytes` names: its unwind actions and catch handlers.
///
/// `target` resolves the pointer field at the given byte offset of `bytes`.
/// `None` when no relocation names it, which is the case of a null field.
/// Pointers may name records before `start`, such as an unwind map, so `bytes` is the whole section.
/// Type descriptors are pointers too; they are not code and are never returned.
///
/// # Errors
/// [`FuncInfoError`] for a table without a `FuncInfo` signature, a record beyond the bytes, or a negative count.
/// Also a state or try interval that its map does not admit, or a counted record whose table pointer is absent.
pub fn funcinfo_code_targets<T: Copy>(
    bytes: &[u8],
    start: usize,
    target: &dyn Fn(usize) -> Option<FuncInfoTarget<T>>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<T>, FuncInfoWalkError> {
    let section = SectionFuncInfo {
        bytes: SliceSource::new(0, bytes),
        target,
    };
    let header = VirtualAddress::new(u64::try_from(start).unwrap_or(u64::MAX));
    walk(&section, header, budget).map_err(|error| walk_error(error, bytes.len()))
}

/// The record source of one section: its bytes at section offsets, and its pointers through the relocation resolver.
struct SectionFuncInfo<'bytes, 'target, T> {
    bytes: SliceSource<'bytes>,
    target: &'target dyn Fn(usize) -> Option<FuncInfoTarget<T>>,
}

impl<T: Copy> RecordSource for SectionFuncInfo<'_, '_, T> {
    fn read<R: Pod>(&self, address: VirtualAddress) -> Result<R, MsvcMetadataError> {
        self.bytes.read(address)
    }

    fn span(&self, address: VirtualAddress, length: usize) -> Result<&[u8], MsvcMetadataError> {
        self.bytes.span(address, length)
    }

    fn table(&self, field: VirtualAddress) -> Result<Option<VirtualAddress>, MsvcMetadataError> {
        Ok(match (self.target)(offset_of_field(field)) {
            Some(FuncInfoTarget::Local(at)) => {
                Some(VirtualAddress::new(u64::try_from(at).unwrap_or(u64::MAX)))
            }
            Some(FuncInfoTarget::Remote(_)) | None => None,
        })
    }

    fn names_remote_code(&self, field: VirtualAddress) -> Result<bool, MsvcMetadataError> {
        Ok(matches!(
            (self.target)(offset_of_field(field)),
            Some(FuncInfoTarget::Remote(_))
        ))
    }
}

/// The code target of the pointer field at `field`, when the relocation names code outside the table.
fn remote<T: Copy>(section: &SectionFuncInfo<'_, '_, T>, field: VirtualAddress) -> Option<T> {
    match (section.target)(offset_of_field(field)) {
        Some(FuncInfoTarget::Remote(address)) => Some(address),
        Some(FuncInfoTarget::Local(_)) | None => None,
    }
}

/// The section offset of a pointer field, which is its address in the section's own coordinates.
fn offset_of_field(field: VirtualAddress) -> usize {
    usize::try_from(field.get()).unwrap_or(usize::MAX)
}

/// The table that the pointer field at `field` names in this section, refused when it names code elsewhere.
fn coff_table_at<T: Copy>(
    section: &SectionFuncInfo<'_, '_, T>,
    field: VirtualAddress,
) -> Result<VirtualAddress, CoffWalkRefusal> {
    if section
        .names_remote_code(field)
        .map_err(FuncInfoRecordError::Metadata)?
    {
        return Err(CoffWalkRefusal::Remote { address: field });
    }
    Ok(maps::table_at(section, field)?)
}

/// The code targets of one `FuncInfo` table: unwind actions first, then catch handlers in table order.
fn walk<T: Copy>(
    section: &SectionFuncInfo<'_, '_, T>,
    header: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<T>, CoffWalkRefusal> {
    let (raw, _version) = read_header(section, header).map_err(FuncInfoRecordError::from)?;
    let states = maps::non_negative(i32::from_le(raw.max_state), FuncInfoCount::MaxState, header)?;
    let try_blocks = maps::non_negative(
        u32::from_le(raw.try_blocks).cast_signed(),
        FuncInfoCount::TryBlocks,
        header,
    )?;
    let unwind = if states == 0 {
        Vec::new()
    } else {
        let map = coff_table_at(
            section,
            maps::field_at(header, offset_of!(FuncInfo, unwind_map)),
        )?;
        maps::unwind(section, map, states, budget)?
    };
    let tries = if try_blocks == 0 {
        Vec::new()
    } else {
        let map = coff_table_at(
            section,
            maps::field_at(header, offset_of!(FuncInfo, try_block_map)),
        )?;
        maps::tries(section, map, try_blocks, states, budget)?
    };
    let unwind_actions = unwind
        .iter()
        .filter_map(|record| remote(section, record.action_field));
    let mut catch_targets = Vec::new();
    for record in &tries {
        let catches = maps::handlers(
            section,
            record.handler_array_field,
            record.catch_count,
            |field| coff_table_at(section, field),
            budget,
        )?;
        catch_targets.extend(
            catches
                .iter()
                .filter_map(|handler| remote(section, handler.handler_field)),
        );
    }
    Ok(unwind_actions.chain(catch_targets).collect())
}

/// The walk refusal in the terms of the section: a record beyond the bytes is `Truncated`.
///
/// A pass stop is a budget refusal.
fn walk_error(error: CoffWalkRefusal, section_bytes: usize) -> FuncInfoWalkError {
    match error {
        CoffWalkRefusal::Remote { address } => {
            FuncInfoWalkError::Table(FuncInfoError::RemoteTable {
                offset: offset_of_field(address),
            })
        }
        CoffWalkRefusal::Record(error) => record_walk_error(error, section_bytes),
    }
}

/// The walk refusal of a record, in the terms of the section.
fn record_walk_error(error: FuncInfoRecordError, section_bytes: usize) -> FuncInfoWalkError {
    let table = match error {
        FuncInfoRecordError::Stop(stop) => return FuncInfoWalkError::Budget(stop),
        FuncInfoRecordError::Metadata(MsvcMetadataError::Unmapped { address, .. }) => {
            FuncInfoError::Truncated {
                offset: offset_of_field(address),
                bytes: section_bytes,
            }
        }
        FuncInfoRecordError::Metadata(MsvcMetadataError::Exception(
            MsvcExceptionError::Signature { magic },
        )) => FuncInfoError::Signature { magic },
        FuncInfoRecordError::Metadata(source) => FuncInfoError::Source(source),
        FuncInfoRecordError::Count { field, value, .. } => FuncInfoError::Count { field, value },
        FuncInfoRecordError::StateRange { state, count, .. } => {
            FuncInfoError::StateRange { state, count }
        }
        FuncInfoRecordError::UnwindOrder {
            state, to_state, ..
        } => FuncInfoError::UnwindOrder { state, to_state },
        FuncInfoRecordError::TryRange {
            low,
            high,
            catch_high,
            ..
        } => FuncInfoError::TryRange {
            low,
            high,
            catch_high,
        },
        FuncInfoRecordError::Unlinked { address } => FuncInfoError::Unlinked {
            offset: offset_of_field(address),
        },
    };
    FuncInfoWalkError::Table(table)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pelite::pe32::image::UnwindMapEntry;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    use super::{
        FuncInfoCount, FuncInfoError, FuncInfoTarget, FuncInfoWalkError, funcinfo_code_targets,
    };
    use crate::exceptions::constants::VC8_MAGIC;

    /// Decodes the table at `START` under a pass with the default bounds and the given deadline budget.
    fn decode_within(
        bytes: &[u8],
        fields: &[(usize, FuncInfoTarget<u32>)],
        pass_time: Duration,
    ) -> Result<Vec<u32>, FuncInfoWalkError> {
        let bounds = ResourceBounds::builder()
            .pass_time_budget_ms(u64::try_from(pass_time.as_millis()).unwrap())
            .build();
        let ctx = precision_fixtures::checked_pass_context(
            &bounds,
            precision_msvc::MsvcMetadata::resource_declarations(&crate::PeliteMsvcMetadata),
        );
        let mut budget = PassBudget::new(&ctx);
        funcinfo_code_targets(bytes, START, &resolve(fields), &mut budget)
    }

    /// Decodes the table at `START` under a pass with the default time budget.
    fn decode(
        bytes: &[u8],
        fields: &[(usize, FuncInfoTarget<u32>)],
    ) -> Result<Vec<u32>, FuncInfoWalkError> {
        decode_within(bytes, fields, ResourceBounds::default().pass_time_budget())
    }

    /// Section offset where the `FuncInfo` header begins, after an unrelated leading word.
    const START: usize = 4;
    /// Section offset of the unwind map that the header names.
    const UNWIND_MAP: usize = 44;
    /// Section offset of the try block map that the header names.
    const TRY_BLOCKS: usize = 64;
    /// Section offset of the catch handler array that the try block names.
    const HANDLERS: usize = 84;
    /// Target of the unwind action and of the catch handler, both in the same section as the table.
    const ACTION: u32 = 0x100;
    const HANDLER: u32 = 0x200;
    /// Target of the catch handler's type descriptor, which is data and never code.
    const TYPE_DESCRIPTOR: u32 = 0x300;

    /// A table that the closure resolves: one unwind entry, one try block with one catch.
    fn table(max_state: i32, catches: i32) -> (Vec<u8>, Vec<(usize, FuncInfoTarget<u32>)>) {
        let mut bytes = vec![0; HANDLERS + 16 + 4];
        let mut put = |at: usize, word: u32| {
            if let Some(slot) = bytes.get_mut(at..at + 4) {
                slot.copy_from_slice(&word.to_le_bytes());
            }
        };
        put(START, VC8_MAGIC);
        put(START + 4, u32::from_le_bytes(max_state.to_le_bytes()));
        put(START + 8, 0);
        put(START + 12, 1);
        put(START + 16, 0);
        put(UNWIND_MAP, u32::from_le_bytes((-1i32).to_le_bytes()));
        put(UNWIND_MAP + 4, 0);
        put(TRY_BLOCKS + 12, u32::from_le_bytes(catches.to_le_bytes()));
        put(TRY_BLOCKS + 16, 0);
        put(HANDLERS + 4, TYPE_DESCRIPTOR);
        put(HANDLERS + 12, HANDLER);
        let fields = vec![
            (START + 8, FuncInfoTarget::Local(UNWIND_MAP)),
            (START + 16, FuncInfoTarget::Local(TRY_BLOCKS)),
            (UNWIND_MAP + 4, FuncInfoTarget::Remote(ACTION)),
            (TRY_BLOCKS + 16, FuncInfoTarget::Local(HANDLERS)),
            (HANDLERS + 4, FuncInfoTarget::Remote(TYPE_DESCRIPTOR)),
            (HANDLERS + 12, FuncInfoTarget::Remote(HANDLER)),
        ];
        (bytes, fields)
    }

    /// A table whose unwind map pointer names code outside the table, which is not an absent table.
    #[test]
    fn a_table_pointer_into_other_code_is_refused_as_remote_not_absent() {
        let (bytes, mut fields) = table(1, 0);
        fields.retain(|(field, _)| *field != START + 8);
        fields.push((START + 8, FuncInfoTarget::Remote(ACTION)));
        assert!(
            matches!(
                decode(&bytes, &fields),
                Err(FuncInfoWalkError::Table(FuncInfoError::RemoteTable { offset }))
                    if offset == START + 8
            ),
            "a pointer that names code elsewhere is a remote table, never an absent one"
        );
    }

    /// A table whose unwind map holds one entry per given `to_state`, each naming the same action.
    fn unwind_table(to_states: &[i32]) -> (Vec<u8>, Vec<(usize, FuncInfoTarget<u32>)>) {
        let (mut bytes, mut fields) = table(i32::try_from(to_states.len()).unwrap_or(0), 0);
        for (index, to_state) in to_states.iter().enumerate() {
            let entry = UNWIND_MAP + index * size_of::<UnwindMapEntry>();
            bytes[entry..entry + 4].copy_from_slice(&to_state.to_le_bytes());
            fields.push((entry + 4, FuncInfoTarget::Remote(ACTION)));
        }
        (bytes, fields)
    }

    fn resolve(
        fields: &[(usize, FuncInfoTarget<u32>)],
    ) -> impl Fn(usize) -> Option<FuncInfoTarget<u32>> + '_ {
        move |at| {
            fields
                .iter()
                .find(|(field, _)| *field == at)
                .map(|(_, target)| *target)
        }
    }

    #[test]
    fn unwind_actions_and_catch_handlers_are_the_code_targets_and_types_are_not() {
        let (bytes, fields) = table(1, 1);

        let code = decode(&bytes, &fields).unwrap();

        assert_eq!(code, vec![ACTION, HANDLER]);
    }

    #[test]
    fn a_table_without_a_compiler_signature_is_refused() {
        let (mut bytes, fields) = table(1, 1);
        bytes[START..START + 4].copy_from_slice(&0x1234_5678u32.to_le_bytes());

        assert!(matches!(
            decode(&bytes, &fields),
            Err(FuncInfoWalkError::Table(FuncInfoError::Signature {
                magic: 0x1234_5678
            }))
        ));
    }

    #[test]
    fn a_negative_catch_count_is_a_count_refusal() {
        let (bytes, fields) = table(1, -1);

        let refused = decode(&bytes, &fields);

        assert!(matches!(
            refused,
            Err(FuncInfoWalkError::Table(FuncInfoError::Count {
                field: FuncInfoCount::Catches,
                value: -1,
            }))
        ));
    }

    #[test]
    fn an_unwind_entry_that_names_a_state_it_does_not_follow_is_refused() {
        let (bytes, fields) = unwind_table(&[-1, 1]);

        let refused = decode(&bytes, &fields);

        assert!(matches!(
            refused,
            Err(FuncInfoWalkError::Table(FuncInfoError::UnwindOrder {
                state: 1,
                to_state: 1,
            }))
        ));
    }

    #[test]
    fn an_unwind_entry_below_the_terminal_state_is_refused() {
        let (bytes, fields) = unwind_table(&[-2]);

        let refused = decode(&bytes, &fields);

        assert!(matches!(
            refused,
            Err(FuncInfoWalkError::Table(FuncInfoError::StateRange {
                state: -2,
                count: 1,
            }))
        ));
    }

    #[test]
    fn an_unordered_try_interval_is_refused() {
        let (mut bytes, fields) = table(1, 1);
        bytes[TRY_BLOCKS + 4..TRY_BLOCKS + 8].copy_from_slice(&(-1i32).to_le_bytes());

        let refused = decode(&bytes, &fields);

        assert!(matches!(
            refused,
            Err(FuncInfoWalkError::Table(FuncInfoError::TryRange {
                low: 0,
                high: -1,
                catch_high: 0,
            }))
        ));
    }

    #[test]
    fn a_try_state_beyond_the_unwind_count_is_refused() {
        let (mut bytes, fields) = table(1, 1);
        bytes[TRY_BLOCKS + 4..TRY_BLOCKS + 8].copy_from_slice(&5i32.to_le_bytes());

        let refused = decode(&bytes, &fields);

        assert!(matches!(
            refused,
            Err(FuncInfoWalkError::Table(FuncInfoError::StateRange {
                state: 5,
                count: 1,
            }))
        ));
    }

    #[test]
    fn a_stopped_pass_refuses_the_walk_without_partial_targets() {
        let (bytes, fields) = table(1, 1);

        let refused = decode_within(&bytes, &fields, Duration::ZERO);

        assert!(matches!(refused, Err(FuncInfoWalkError::Budget(_))));
    }
}
