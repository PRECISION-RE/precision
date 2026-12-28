use crate::{JournalError, constants::CONFLICTS_TABLE};
use precision_claims::ConflictId;
use precision_project_format::ConflictFile;
use precision_resource_bounds::ResourceBounds;
use precision_store::{StoreRead, StoreWriter};

use super::record_files::{
    parse_index_identity, read_indexed_file, read_indexed_files, write_indexed_file,
};

/// Conflict identity retained by a canonical text index key.
pub(crate) fn conflict_from_key(key: &[u8]) -> Result<ConflictId, JournalError> {
    parse_index_identity(
        key,
        JournalError::ConflictKeyEncoding,
        JournalError::ConflictKeyIdentity,
    )
}
/// Current retained reviews; empty when the canonical file is absent.
pub(crate) fn read_conflict(
    reader: &impl StoreRead,
    conflict: ConflictId,
    bounds: &ResourceBounds,
) -> Result<ConflictFile, JournalError> {
    read_indexed_file(
        reader,
        CONFLICTS_TABLE,
        conflict.to_string().as_bytes(),
        || ConflictFile::empty(conflict),
        |bytes| parse_file(conflict, bytes, bounds),
    )
}
/// All current review files from the supplied committed snapshot or writer pre-image.
pub(crate) fn read_conflicts(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<Vec<ConflictFile>, JournalError> {
    read_indexed_files(
        reader,
        CONFLICTS_TABLE,
        |key, bytes| parse_file(conflict_from_key(key)?, bytes, bounds),
        ConflictFile::conflict,
    )
}

/// Readable review files in canonical order, and each unreadable file with its conflict and typed cause.
pub(crate) type ConflictListing = (Vec<ConflictFile>, Vec<(ConflictId, JournalError)>);

/// Every retained review file, each unreadable one set aside with its typed cause.
///
/// A corrupt file refuses only its own conflict; a key that names no conflict still fails the whole read,
/// because no conflict identity can be reported for it.
pub(crate) fn read_conflict_listing(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<ConflictListing, JournalError> {
    let mut files = Vec::new();
    let mut refused = Vec::new();
    for row in reader.scan_from(CONFLICTS_TABLE, &[], usize::MAX)? {
        let conflict = conflict_from_key(row.key())?;
        match parse_file(conflict, row.value(), bounds) {
            Ok(file) => files.push(file),
            Err(error) => refused.push((conflict, error)),
        }
    }
    files.sort_unstable_by_key(ConflictFile::conflict);
    Ok((files, refused))
}
/// Reader-equivalent admission before persisting a review file or its explicit deletion.
pub(crate) fn write_conflict(
    writer: &mut impl StoreWriter,
    file: &ConflictFile,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    let key = file.conflict().to_string();
    let bytes = if file.is_empty() {
        None
    } else {
        Some(file.to_bytes_bounded(bounds)?)
    };
    write_indexed_file(writer, CONFLICTS_TABLE, key.as_bytes(), bytes.as_deref())
}

pub(super) fn parse_file(
    conflict: ConflictId,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<ConflictFile, JournalError> {
    ConflictFile::parse(conflict, bytes, bounds).map_err(|source| {
        JournalError::CorruptConflictIndex {
            conflict,
            source: Box::new(source).into(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_keys_require_full_canonical_identity_and_preserve_distinct_sources() {
        let text = "ab".repeat(32);
        assert_eq!(
            conflict_from_key(text.as_bytes()).unwrap().to_string(),
            text
        );
        assert!(matches!(
            conflict_from_key(&[0xff]),
            Err(JournalError::ConflictKeyEncoding(_))
        ));
        for malformed in ["", "ab", &"AB".repeat(32)] {
            assert!(matches!(
                conflict_from_key(malformed.as_bytes()),
                Err(JournalError::ConflictKeyIdentity(_))
            ));
        }
    }
}
