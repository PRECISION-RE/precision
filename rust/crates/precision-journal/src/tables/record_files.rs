use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use precision_store::{StoreRead, StoreWriter, TableName};

use crate::JournalError;
use crate::constants::{
    CONFLICTS_TABLE, ENTITIES_TABLE, MANIFEST_KEY, MANIFEST_TABLE, MERGE_REVIEWS_TABLE,
};
use precision_project_format::{EntityPath, FormatVersion, ProjectFile, ProjectManifest};
use precision_resource_bounds::ResourceBounds;

use super::access::{inspect_value, parse_indexed_entity, visit_records};

/// Visit each validated current file under its row guard without collecting a second tree.
/// The journal still diagnoses corruption in rows superseded by a historical cut.
pub(crate) fn visit_current_files(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &FormatVersion,
    mut retained: u64,
    mut visit: impl FnMut(ProjectFile, &[u8]) -> Result<u64, JournalError>,
) -> Result<bool, JournalError> {
    visit_records(reader, ENTITIES_TABLE, |key, bytes| {
        let element = parse_indexed_entity(key, bytes, bounds, retained)?.element();
        retained = visit(ProjectFile::Entity(EntityPath::for_element(element)), bytes)?;
        Ok(())
    })?;
    visit_records(reader, CONFLICTS_TABLE, |key, bytes| {
        let id = super::conflict_from_key(key)?;
        let path = super::conflicts::parse_file(id, bytes, bounds)?.path();
        visit(ProjectFile::Conflict(path), bytes)?;
        Ok(())
    })?;
    visit_records(reader, MERGE_REVIEWS_TABLE, |key, bytes| {
        let id = super::merge_review_from_key(key)?;
        let path = super::parse_merge_review_file(id, bytes, bounds)?.path();
        visit(ProjectFile::MergeReview(path), bytes)?;
        Ok(())
    })?;
    let present = inspect_value(reader, MANIFEST_TABLE, MANIFEST_KEY, |bytes| {
        ProjectManifest::parse_for_version(bytes, bounds, supported)
            .map_err(|source| JournalError::CorruptManifestIndex { source })?;
        visit(ProjectFile::Manifest, bytes)
    })?;
    // A missing manifest is initial only if no entry ever wrote it.
    Ok(present.transpose()?.is_some())
}

pub(super) fn parse_index_identity<Identity: FromStr>(
    key: &[u8],
    encoding_error: impl FnOnce(std::str::Utf8Error) -> JournalError,
    identity_error: impl FnOnce(Identity::Err) -> JournalError,
) -> Result<Identity, JournalError> {
    std::str::from_utf8(key)
        .map_err(encoding_error)?
        .parse()
        .map_err(identity_error)
}

pub(super) fn read_indexed_file<File>(
    reader: &impl StoreRead,
    table: TableName<'_>,
    key: &[u8],
    absent: impl FnOnce() -> File,
    parse: impl FnOnce(&[u8]) -> Result<File, JournalError>,
) -> Result<File, JournalError> {
    match reader.get(table, key)? {
        None => Ok(absent()),
        Some(bytes) => parse(&bytes),
    }
}

pub(super) fn read_indexed_files<File, Identity: Ord>(
    reader: &impl StoreRead,
    table: TableName<'_>,
    parse: impl Fn(&[u8], &[u8]) -> Result<File, JournalError>,
    identity: impl Fn(&File) -> Identity,
) -> Result<Vec<File>, JournalError> {
    let mut files = Vec::new();
    for row in reader.scan_from(table, &[], usize::MAX)? {
        files.push(parse(row.key(), row.value())?);
    }
    files.sort_unstable_by_key(identity);
    Ok(files)
}

pub(super) fn write_indexed_file(
    writer: &mut impl StoreWriter,
    table: TableName<'_>,
    key: &[u8],
    bytes: Option<&[u8]>,
) -> Result<(), JournalError> {
    match bytes {
        None => writer.delete(table, key)?,
        Some(bytes) => writer.put(table, key, bytes)?,
    }
    Ok(())
}

pub(crate) fn pair_imported_files<'a, File: Clone + 'a, Identity: Copy + Ord + 'a>(
    current: Vec<File>,
    imported: &'a BTreeMap<Identity, File>,
    identity: impl Fn(&File) -> Identity,
    empty: impl Fn(Identity) -> File + 'a,
) -> impl Iterator<Item = (Identity, File, File)> + 'a {
    let indexed: BTreeMap<_, _> = current
        .into_iter()
        .map(|file| (identity(&file), file))
        .collect();
    let ids: BTreeSet<_> = indexed.keys().chain(imported.keys()).copied().collect();
    ids.into_iter().map(move |id| {
        let before = indexed.get(&id).cloned().unwrap_or_else(|| empty(id));
        let after = imported.get(&id).cloned().unwrap_or_else(|| empty(id));
        (id, before, after)
    })
}
