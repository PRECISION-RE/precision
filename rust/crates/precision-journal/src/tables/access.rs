use super::constants::{
    ADDRESS_ELEMENT_KEY_BYTES, ADDRESS_KEY_BYTES, FILE_IMAGE_TAG, INPUT_KEY_BYTES,
    RUNTIME_IMAGE_TAG, TYPE_ELEMENT_KEY_BYTES, TYPE_ELEMENT_TAG,
};
use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::Element;
use precision_project_format::{EntityFile, ProjectManifest, decode_record, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{StoreRead, StoreWriter, TableName};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::ops::ControlFlow;

use crate::constants::{ENTITIES_TABLE, JOURNAL_TABLE, MANIFEST_KEY, MANIFEST_TABLE, STATE_TABLE};
use crate::entry::JournalEntry;
use crate::error::JournalError;
use crate::numbering::Sequence;

/// Projects a single borrowed row while its store guard is live. Absence and a store failure stay distinct.
pub(crate) fn inspect_value<T>(
    reader: &impl StoreRead,
    table: TableName<'_>,
    key: &[u8],
    mut inspect: impl FnMut(&[u8]) -> T,
) -> Result<Option<T>, JournalError> {
    let mut result = None;
    reader.visit(table, key, &mut |_, bytes| {
        result = Some(inspect(bytes));
        ControlFlow::Break(())
    })?;
    Ok(result)
}

/// Walk a table without owning any row. The first typed refusal ends the store visit.
pub(crate) fn visit_records(
    reader: &impl StoreRead,
    table: TableName<'_>,
    mut inspect: impl FnMut(&[u8], &[u8]) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    use std::ops::Bound;

    let mut result = Ok(());
    reader.visit_range(
        table,
        Bound::Unbounded,
        Bound::Unbounded,
        &mut |key, bytes| match inspect(key, bytes) {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => {
                result = Err(error);
                ControlFlow::Break(())
            }
        },
    )?;
    result
}

/// Index key of an address or semantic type; address-key bytes preserve their canonical layout.
pub(crate) fn element_key(element: Element) -> Vec<u8> {
    match element {
        Element::Type { type_id } => {
            let mut key = Vec::with_capacity(TYPE_ELEMENT_KEY_BYTES);
            key.push(TYPE_ELEMENT_TAG);
            key.extend_from_slice(type_id.digest());
            key
        }
        Element::Address(element) => address_key(element),
    }
}

fn address_key(element: precision_claims::AddressElement) -> Vec<u8> {
    let (tag, address) = match element.address() {
        StageAddress::FileImage(offset) => (FILE_IMAGE_TAG, offset.get()),
        StageAddress::RuntimeImage(address) => (RUNTIME_IMAGE_TAG, address.get()),
    };
    let mut key = Vec::with_capacity(ADDRESS_ELEMENT_KEY_BYTES);
    key.extend_from_slice(element.input().digest());
    key.push(tag);
    key.extend_from_slice(&address.to_be_bytes());
    key
}

/// Element encoded by one canonical index key, or none for malformed keys.
pub(crate) fn element_from_key(key: &[u8]) -> Option<Element> {
    if key.len() == TYPE_ELEMENT_KEY_BYTES {
        let (tag, digest) = key.split_first()?;
        if *tag != TYPE_ELEMENT_TAG {
            return None;
        }
        let digest = <[u8; precision_types::TYPE_ID_DIGEST_BYTES]>::try_from(digest).ok()?;
        return Some(Element::Type {
            type_id: precision_types::TypeId::from_digest(digest),
        });
    }
    if key.len() != ADDRESS_ELEMENT_KEY_BYTES {
        return None;
    }
    let (input_bytes, rest) = key.split_at_checked(INPUT_KEY_BYTES)?;
    let input = InputIdentity::from_digest(<[u8; INPUT_KEY_BYTES]>::try_from(input_bytes).ok()?);
    let (tag, address) = rest.split_first()?;
    let address = u64::from_be_bytes(<[u8; ADDRESS_KEY_BYTES]>::try_from(address).ok()?);
    match *tag {
        FILE_IMAGE_TAG => Some(Element::new(
            input,
            StageAddress::FileImage(FileOffset::new(address)),
        )),
        RUNTIME_IMAGE_TAG => Some(Element::new(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(address)),
        )),
        _ => None,
    }
}

/// Current file of `element` in the index; empty when absent.
pub(crate) fn read_entity(
    reader: &impl StoreRead,
    element: Element,
    bounds: &ResourceBounds,
) -> Result<EntityFile, JournalError> {
    match reader.get(ENTITIES_TABLE, &element_key(element))? {
        None => Ok(EntityFile::empty(element)),
        Some(bytes) => EntityFile::parse(element, &bytes, bounds).map_err(|source| {
            JournalError::CorruptIndex {
                element,
                source: Box::new(source).into(),
            }
        }),
    }
}

/// Copy an admitted row or diagnostic without trusting its length to the allocator.
pub(crate) fn copy_index_bytes(
    bytes: &[u8],
    bounds: &ResourceBounds,
    retained: u64,
) -> Result<Vec<u8>, JournalError> {
    bounds.checked_total(ResourceBound::PassMemory, retained, bytes.len() as u64)?;
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(bytes.len())
        .map_err(JournalError::RetainedBytesAllocation)?;
    owned.extend_from_slice(bytes);
    Ok(owned)
}

pub(super) fn parse_indexed_entity(
    key: &[u8],
    bytes: &[u8],
    bounds: &ResourceBounds,
    retained: u64,
) -> Result<EntityFile, JournalError> {
    let Some(element) = element_from_key(key) else {
        return Err(JournalError::EntityKeyEncoding {
            key: copy_index_bytes(key, bounds, retained)?,
        });
    };
    EntityFile::parse(element, bytes, bounds).map_err(|source| JournalError::CorruptIndex {
        element,
        source: Box::new(source).into(),
    })
}

/// Every current canonical entity file from the supplied transactional reader.
pub(crate) fn read_entities(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<Vec<EntityFile>, JournalError> {
    let mut files = Vec::new();
    visit_records(reader, ENTITIES_TABLE, |key, bytes| {
        files.push(parse_indexed_entity(key, bytes, bounds, 0)?);
        Ok(())
    })?;
    files.sort_unstable_by_key(EntityFile::element);
    Ok(files)
}

/// Puts `file` in the index, or removes the element when the file is empty.
pub(crate) fn write_entity(
    writer: &mut impl StoreWriter,
    file: &EntityFile,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    let key = element_key(file.element());
    if file.is_empty() {
        writer.delete(ENTITIES_TABLE, &key)?;
    } else {
        writer.put(ENTITIES_TABLE, &key, &file.to_bytes_bounded(bounds)?)?;
    }
    Ok(())
}

/// The current manifest in the index; the manifest of a new project when none was ever written.
pub(crate) fn read_manifest(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &precision_project_format::FormatVersion,
) -> Result<ProjectManifest, JournalError> {
    match reader.get(MANIFEST_TABLE, MANIFEST_KEY)? {
        None => Ok(ProjectManifest::builder().format(supported.clone()).build()),
        Some(bytes) => ProjectManifest::parse_for_version(&bytes, bounds, supported)
            .map_err(|source| JournalError::CorruptManifestIndex { source }),
    }
}

/// Puts `manifest` in the index.
pub(crate) fn write_manifest(
    writer: &mut impl StoreWriter,
    manifest: &ProjectManifest,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    writer.put(
        MANIFEST_TABLE,
        MANIFEST_KEY,
        &manifest.to_bytes_bounded(bounds)?,
    )?;
    Ok(())
}

/// The entry at `sequence`.
pub(crate) fn read_entry(
    reader: &impl StoreRead,
    sequence: Sequence,
    bounds: &ResourceBounds,
) -> Result<Option<JournalEntry>, JournalError> {
    inspect_value(reader, JOURNAL_TABLE, &sequence.key(), |bytes| {
        super::decode_entry(sequence, bytes, bounds)
    })?
    .transpose()
}

/// Puts `entry` in the journal.
pub(crate) fn write_entry(
    writer: &mut impl StoreWriter,
    entry: &JournalEntry,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    super::admit_entry(entry, bounds)?;
    let bytes = encode_record(entry).map_err(|source| JournalError::CorruptRecord {
        table: "journal",
        source,
    })?;
    bounds.check(
        precision_resource_bounds::ResourceBound::PassMemory,
        bytes.len() as u64,
    )?;
    writer.put(JOURNAL_TABLE, &entry.sequence().key(), &bytes)?;
    Ok(())
}

/// Decode a borrowed journal key. Only the exact malformed diagnostic needs storage.
pub(super) fn journal_sequence(
    key: &[u8],
    bounds: &ResourceBounds,
    retained: u64,
) -> Result<Sequence, JournalError> {
    if let Some(sequence) = Sequence::from_key(key) {
        return Ok(sequence);
    }
    Err(JournalError::SequenceKeyEncoding {
        key: copy_index_bytes(key, bounds, retained)?,
    })
}

/// The last sequence needs only its key, regardless of the size of the journal entry.
pub(crate) fn last_sequence(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<Sequence, JournalError> {
    let mut last = Ok(Sequence::NONE);
    reader.visit_last(JOURNAL_TABLE, &mut |key, _| {
        last = journal_sequence(key, bounds, 0);
        ControlFlow::Break(())
    })?;
    last
}

/// The watermark kept under `key` in the state table, [`Sequence::NONE`] when it was never set.
pub(crate) fn read_watermark(
    reader: &impl StoreRead,
    key: &[u8],
    bounds: &ResourceBounds,
) -> Result<Sequence, JournalError> {
    inspect_value(reader, STATE_TABLE, key, |bytes| {
        if let Some(sequence) = Sequence::from_key(bytes) {
            return Ok(sequence);
        }
        let value = copy_index_bytes(bytes, bounds, key.len() as u64)?;
        Err(JournalError::WatermarkEncoding {
            key: copy_index_bytes(key, bounds, value.len() as u64)?,
            value,
        })
    })?
    .unwrap_or(Ok(Sequence::NONE))
}

/// Sets the watermark kept under `key` in the state table.
pub(crate) fn write_watermark(
    writer: &mut impl StoreWriter,
    key: &[u8],
    value: Sequence,
) -> Result<(), JournalError> {
    writer.put(STATE_TABLE, key, &value.key())?;
    Ok(())
}

/// Reads a canonical record of `table`.
pub(crate) fn decode<T: Serialize + DeserializeOwned>(
    table: &'static str,
    bytes: &[u8],
) -> Result<T, JournalError> {
    decode_record(bytes).map_err(|source| JournalError::CorruptRecord { table, source })
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::Element;

    use super::{ADDRESS_ELEMENT_KEY_BYTES, element_from_key, element_key};

    fn input(content: &[u8]) -> InputIdentity {
        InputIdentity::of_content(content)
    }

    fn runtime(address: u64) -> Element {
        Element::new(
            input(b"a"),
            StageAddress::RuntimeImage(VirtualAddress::new(address)),
        )
    }

    #[test]
    fn a_key_spells_its_element_back() {
        for element in [
            runtime(0),
            runtime(u64::MAX),
            Element::new(input(b"b"), StageAddress::FileImage(FileOffset::new(4096))),
        ] {
            assert_eq!(element_from_key(&element_key(element)), Some(element));
        }
    }

    #[test]
    fn keys_order_like_the_elements_they_spell() {
        let file = Element::new(
            input(b"a"),
            StageAddress::FileImage(FileOffset::new(u64::MAX)),
        );
        assert!(element_key(file) < element_key(runtime(0)));
        assert!(element_key(runtime(255)) < element_key(runtime(256)));
        let other = Element::new(input(b"b"), StageAddress::FileImage(FileOffset::new(0)));
        assert_eq!(
            runtime(0).cmp(&other),
            element_key(runtime(0)).cmp(&element_key(other))
        );
    }

    #[test]
    fn a_key_of_the_wrong_shape_spells_no_element() {
        assert_eq!(element_from_key(&[]), None);
        assert_eq!(element_from_key(&[1, 2, 3]), None);
        let mut unknown_stage = element_key(runtime(0));
        if let Some(stage) = unknown_stage.get_mut(ADDRESS_ELEMENT_KEY_BYTES - 9) {
            *stage = 9;
        }
        assert_eq!(element_from_key(&unknown_stage), None);
    }

    #[test]
    fn semantic_type_keys_are_disjoint_from_preserved_address_keys() {
        let type_id = precision_types::TypeId::from_digest([1; 32]);
        let element = Element::Type { type_id };
        let key = element_key(element);
        assert_eq!(key, [vec![2], vec![1; 32]].concat());
        assert_eq!(element_from_key(&key), Some(element));
        let address = Element::new(
            InputIdentity::from_digest([1; 32]),
            StageAddress::FileImage(FileOffset::new(0)),
        );
        assert_eq!(element_key(address), [vec![1; 32], vec![0; 9]].concat());
        assert_ne!(element_key(address), key);
        assert_eq!(element_from_key(&key[..32]), None);
        let mut wrong_tag = key.clone();
        wrong_tag[0] = 0;
        assert_eq!(element_from_key(&wrong_tag), None);
        let mut oversized = key;
        oversized.push(0);
        assert_eq!(element_from_key(&oversized), None);
    }
}
