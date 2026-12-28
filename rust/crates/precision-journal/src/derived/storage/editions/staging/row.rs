use super::super::location::EditionLocation;
use super::record_id::ImmutableRecordId;
use super::value::ImmutableValue;

/// Borrowed immutable key/value and its fixed diagnostic owner.
pub(super) struct ImmutableRow<'row> {
    pub(super) location: EditionLocation,
    pub(super) record: ImmutableRecordId,
    pub(super) key: &'row [u8],
    pub(super) value: ImmutableValue<'row>,
}
