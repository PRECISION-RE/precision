use std::mem::offset_of;

use pelite::pe32::image::{HandlerType, TryBlockMapEntry, UnwindMapEntry};
use precision_binary_model::VirtualAddress;
use precision_cpp::ExceptionState;
use precision_pass_host::PassBudget;

use super::{HandlerRecord, TryRecord, UnwindRecord};
use crate::error::{FuncInfoCount, FuncInfoRecordError};
use crate::reader::RecordSource;

/// The pointer value of a non-zero image word, or `None` for a null pointer.
pub(super) fn pointer(value: u32) -> Option<VirtualAddress> {
    (value != 0).then_some(VirtualAddress::new(u64::from(value)))
}

/// A counted field as a non-negative count.
pub(super) fn non_negative(
    value: i32,
    field: FuncInfoCount,
    address: VirtualAddress,
) -> Result<u32, FuncInfoRecordError> {
    u32::try_from(value).map_err(|_| FuncInfoRecordError::Count {
        field,
        address,
        value,
    })
}

/// A state that is at least the terminal and below the count of its map.
fn state(
    value: i32,
    count: u32,
    address: VirtualAddress,
) -> Result<ExceptionState, FuncInfoRecordError> {
    if value < -1 || i64::from(value) >= i64::from(count) {
        return Err(FuncInfoRecordError::StateRange {
            address,
            state: value,
            count,
        });
    }
    Ok(ExceptionState::new(value))
}

/// The address of the field at `offset` inside the record at `descriptor`.
pub(super) fn field_at(descriptor: VirtualAddress, offset: usize) -> VirtualAddress {
    VirtualAddress::new(descriptor.get() + offset as u64)
}

/// The unwind map of `count` entries at `table`, each entry checked against the states of its map.
pub(super) fn unwind<S: RecordSource>(
    source: &S,
    table: VirtualAddress,
    count: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<UnwindRecord>, FuncInfoRecordError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    source.array_bytes::<UnwindMapEntry>(table, count, budget)?;
    let mut entries = Vec::new();
    for index in 0..count {
        budget.charge::<UnwindRecord>(0)?;
        let descriptor = field_at(table, index as usize * size_of::<UnwindMapEntry>());
        let raw: UnwindMapEntry = source.read(descriptor)?;
        let next = i32::from_le(raw.to_state);
        let to_state = state(next, count, descriptor)?;
        if i64::from(next) >= i64::from(index) {
            return Err(FuncInfoRecordError::UnwindOrder {
                address: descriptor,
                state: index,
                to_state: next,
            });
        }
        entries.push(UnwindRecord {
            descriptor,
            state: ExceptionState::new(index.cast_signed()),
            to_state,
            action_field: field_at(descriptor, offset_of!(UnwindMapEntry, action)),
        });
    }
    Ok(entries)
}

/// The catch handlers of `count` entries whose table pointer is at `field`.
pub(super) fn handlers<S: RecordSource, E: From<FuncInfoRecordError>>(
    source: &S,
    field: VirtualAddress,
    count: u32,
    resolve: impl FnOnce(VirtualAddress) -> Result<VirtualAddress, E>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<HandlerRecord>, E> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let table = resolve(field)?;
    Ok(handler_records(source, table, count, budget)?)
}

/// The handler records of `count` entries at `table`.
fn handler_records<S: RecordSource>(
    source: &S,
    table: VirtualAddress,
    count: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<HandlerRecord>, FuncInfoRecordError> {
    source.array_bytes::<HandlerType>(table, count, budget)?;
    let mut entries = Vec::new();
    for index in 0..count {
        budget.charge::<HandlerRecord>(0)?;
        let descriptor = field_at(table, index as usize * size_of::<HandlerType>());
        let raw: HandlerType = source.read(descriptor)?;
        entries.push(HandlerRecord {
            descriptor,
            adjectives: u32::from_le(raw.adjectives),
            type_field: field_at(descriptor, offset_of!(HandlerType, ty)),
            object_displacement: i32::from_le(raw.disp_catch_obj),
            handler_field: field_at(descriptor, offset_of!(HandlerType, address_of_handler)),
        });
    }
    Ok(entries)
}

/// The try block map of `count` entries at `table`, each with its catch handlers.
pub(super) fn tries<S: RecordSource>(
    source: &S,
    table: VirtualAddress,
    count: u32,
    states: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<TryRecord>, FuncInfoRecordError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    source.array_bytes::<TryBlockMapEntry>(table, count, budget)?;
    let mut entries = Vec::new();
    for index in 0..count {
        budget.charge::<TryRecord>(0)?;
        let descriptor = field_at(table, index as usize * size_of::<TryBlockMapEntry>());
        let raw: TryBlockMapEntry = source.read(descriptor)?;
        let low = i32::from_le(raw.try_low);
        let high = i32::from_le(raw.try_high);
        let catch_high = i32::from_le(raw.catch_high);
        let (low_state, high_state, catch_state) = (
            state(low, states, descriptor)?,
            state(high, states, descriptor)?,
            state(catch_high, states, descriptor)?,
        );
        if low < 0 || low > high || high > catch_high {
            return Err(FuncInfoRecordError::TryRange {
                address: descriptor,
                low,
                high,
                catch_high,
            });
        }
        let handler_array_field = field_at(descriptor, offset_of!(TryBlockMapEntry, handler_array));
        let catch_count = non_negative(raw.catches, FuncInfoCount::Catches, descriptor)?;
        entries.push(TryRecord {
            descriptor,
            low: low_state,
            high: high_state,
            catch_high: catch_state,
            handler_array_field,
            catch_count,
        });
    }
    Ok(entries)
}

/// The table that the pointer field at `field` names, refused when the source names none.
pub(super) fn table_at<S: RecordSource>(
    source: &S,
    field: VirtualAddress,
) -> Result<VirtualAddress, FuncInfoRecordError> {
    source
        .table(field)?
        .ok_or(FuncInfoRecordError::Unlinked { address: field })
}

#[cfg(test)]
mod tests {
    use super::{non_negative, unwind};
    use crate::error::{FuncInfoCount, FuncInfoRecordError};
    use crate::reader::SliceSource;
    use precision_binary_model::VirtualAddress;
    use precision_pass_host::{PassBudget, PassContext};
    use precision_resource_bounds::ResourceBounds;

    const BASE: u64 = 0x0040_2000;

    fn context() -> PassContext {
        let bounds = ResourceBounds::default();
        precision_fixtures::checked_pass_context(
            &bounds,
            precision_msvc::MsvcMetadata::resource_declarations(&crate::PeliteMsvcMetadata),
        )
    }

    /// Unwind map entries as `(to_state, action)` pairs, each eight little-endian bytes.
    fn map(entries: &[(i32, u32)]) -> Vec<u8> {
        entries
            .iter()
            .flat_map(|&(to_state, action)| {
                to_state
                    .to_le_bytes()
                    .into_iter()
                    .chain(action.to_le_bytes())
            })
            .collect()
    }

    #[test]
    fn negative_counts_are_refused_and_nonnegative_counts_are_kept() {
        let address = VirtualAddress::new(BASE);
        assert_eq!(
            non_negative(2, FuncInfoCount::MaxState, address).unwrap(),
            2
        );
        assert!(matches!(
            non_negative(-1, FuncInfoCount::MaxState, address),
            Err(FuncInfoRecordError::Count {
                field: FuncInfoCount::MaxState,
                value: -1,
                ..
            })
        ));
    }

    #[test]
    fn unwind_entries_keep_their_actions_and_earlier_destinations() {
        let bytes = map(&[(-1, 0x1000), (0, 0)]);
        let source = SliceSource::new(BASE, &bytes);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);

        let entries = unwind(&source, VirtualAddress::new(BASE), 2, &mut budget).unwrap();

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].to_state.get(), -1);
        assert_eq!(entries[1].to_state.get(), 0);
        assert_eq!(entries[1].action_field, VirtualAddress::new(BASE + 8 + 4));
    }

    #[test]
    fn an_unwind_destination_that_is_not_earlier_is_an_order_refusal() {
        let bytes = map(&[(-1, 0), (1, 0)]);
        let source = SliceSource::new(BASE, &bytes);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);

        let error = unwind(&source, VirtualAddress::new(BASE), 2, &mut budget).unwrap_err();

        assert!(matches!(
            error,
            FuncInfoRecordError::UnwindOrder {
                state: 1,
                to_state: 1,
                ..
            }
        ));
    }

    #[test]
    fn a_state_below_the_terminal_or_beyond_the_count_is_a_range_refusal() {
        let ctx = context();
        for destination in [-2, 2] {
            let bytes = map(&[(destination, 0), (-1, 0)]);
            let source = SliceSource::new(BASE, &bytes);
            let mut budget = PassBudget::new(&ctx);

            let error = unwind(&source, VirtualAddress::new(BASE), 2, &mut budget).unwrap_err();

            assert!(
                matches!(
                    error,
                    FuncInfoRecordError::StateRange { state, count: 2, .. } if state == destination
                ),
                "destination {destination}"
            );
        }
    }

    #[test]
    fn an_empty_map_reads_nothing() {
        let source = SliceSource::new(BASE, &[]);
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);

        let entries = unwind(&source, VirtualAddress::new(BASE), 0, &mut budget).unwrap();
        assert_eq!(entries.len(), 0);
    }
}
