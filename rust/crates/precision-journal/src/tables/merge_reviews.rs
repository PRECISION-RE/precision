use precision_project_format::{MergeRecordId, MergeReviewFile};
use precision_resource_bounds::ResourceBounds;
use precision_store::{StoreRead, StoreWriter};

use super::record_files::{
    parse_index_identity, read_indexed_file, read_indexed_files, write_indexed_file,
};
use crate::{JournalError, constants::MERGE_REVIEWS_TABLE};

/// Semantic merge identity retained by a canonical text index key.
pub(crate) fn merge_review_from_key(key: &[u8]) -> Result<MergeRecordId, JournalError> {
    parse_index_identity(
        key,
        JournalError::MergeReviewKeyEncoding,
        JournalError::MergeReviewKeyIdentity,
    )
}

/// Current immutable reviews, empty when their canonical file is absent.
pub(crate) fn read_merge_review(
    reader: &impl StoreRead,
    record: MergeRecordId,
    bounds: &ResourceBounds,
) -> Result<MergeReviewFile, JournalError> {
    read_indexed_file(
        reader,
        MERGE_REVIEWS_TABLE,
        record.to_string().as_bytes(),
        || MergeReviewFile::empty(record),
        |bytes| parse_merge_review_file(record, bytes, bounds),
    )
}

/// All retained immutable review files from exactly the supplied store snapshot.
pub(crate) fn read_merge_reviews(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<Vec<MergeReviewFile>, JournalError> {
    read_indexed_files(
        reader,
        MERGE_REVIEWS_TABLE,
        |key, bytes| parse_merge_review_file(merge_review_from_key(key)?, bytes, bounds),
        MergeReviewFile::record,
    )
}

/// Reader-equivalent admission before retaining a complete review file or its removal.
pub(crate) fn write_merge_review(
    writer: &mut impl StoreWriter,
    file: &MergeReviewFile,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    let bytes = if file.is_empty() {
        None
    } else {
        Some(file.to_bytes_bounded(bounds)?)
    };
    write_indexed_file(
        writer,
        MERGE_REVIEWS_TABLE,
        file.record().to_string().as_bytes(),
        bytes.as_deref(),
    )
}

pub(crate) fn parse_merge_review_file(
    record: MergeRecordId,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<MergeReviewFile, JournalError> {
    MergeReviewFile::parse(record, bytes, bounds).map_err(|source| {
        JournalError::CorruptMergeReviewIndex {
            record,
            source: Box::new(source).into(),
        }
    })
}
