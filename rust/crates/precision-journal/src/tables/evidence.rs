use crate::{JournalError, constants::EVIDENCE_TABLE};
use precision_claims::EvidenceAddress;
use precision_store::{StoreRead, StoreWriter};

/// Table key of an evidence address: its canonical text.
fn key(address: EvidenceAddress) -> Vec<u8> {
    address.identity().to_string().into_bytes()
}

/// Inspect an evidence file before the backend releases its bytes.
pub(crate) fn read_evidence<T>(
    reader: &impl StoreRead,
    address: EvidenceAddress,
    inspect: impl Fn(&[u8]) -> T,
) -> Result<Option<T>, JournalError> {
    super::inspect_value(reader, EVIDENCE_TABLE, &key(address), inspect)
}

/// Both the journal addition and the index row must name their exact admitted bytes.
pub(super) fn verify_evidence(
    address: EvidenceAddress,
    bytes: &[u8],
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<(), JournalError> {
    bounds.check(
        precision_resource_bounds::ResourceBound::ProjectFileSize,
        bytes.len() as u64,
    )?;
    if precision_project_format::StoredEvidence::address_of(bytes) != address {
        return Err(precision_project_format::EvidenceFileError::Digest { address }.into());
    }
    Ok(())
}

/// Verify and offer each immutable file under its store guard.
pub(crate) fn visit_evidence(
    reader: &impl StoreRead,
    bounds: &precision_resource_bounds::ResourceBounds,
    mut visit: impl FnMut(EvidenceAddress, &[u8]) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    super::access::visit_records(reader, EVIDENCE_TABLE, |key, bytes| {
        let address = EvidenceAddress::new(super::record_files::parse_index_identity(
            key,
            JournalError::EvidenceKeyEncoding,
            JournalError::EvidenceKeyIdentity,
        )?);
        verify_evidence(address, bytes, bounds)?;
        visit(address, bytes)
    })
}

/// An existing file must be byte-identical to the proposed evidence at that address.
pub(crate) fn holds_evidence(
    reader: &impl StoreRead,
    address: EvidenceAddress,
    bytes: &[u8],
) -> Result<bool, JournalError> {
    match read_evidence(reader, address, |held| held == bytes)? {
        None => Ok(false),
        Some(true) => Ok(true),
        Some(false) => Err(JournalError::EvidenceBytesDiffer { address }),
    }
}

/// Adds the bytes of an evidence file; returns `false` when the same bytes are already held.
///
/// # Errors
/// [`JournalError::EvidenceBytesDiffer`] when the address holds other bytes, which are kept.
pub(crate) fn add_evidence(
    writer: &mut impl StoreWriter,
    address: EvidenceAddress,
    bytes: &[u8],
) -> Result<bool, JournalError> {
    if holds_evidence(writer, address, bytes)? {
        return Ok(false);
    }
    writer.put(EVIDENCE_TABLE, &key(address), bytes)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_store::{Store, StoreRead, StoreWriter};
    use precision_store_redb::RedbStore;

    fn address(content: &[u8]) -> EvidenceAddress {
        EvidenceAddress::new(InputIdentity::of_content(content))
    }

    #[test]
    fn a_checkpoint_cannot_rename_a_damaged_evidence_row_to_fit_its_content() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let stored = precision_project_format::StoredEvidence::address_of(b"original");
        let mut writer = store.write().unwrap();
        for (invalid, encoding) in [(b"\xff".as_slice(), true), (b"other", false)] {
            writer.put(EVIDENCE_TABLE, invalid, b"bytes").unwrap();
            let error = visit_evidence(&writer, &bounds, |_, _| panic!("invalid key was visited"))
                .unwrap_err();
            if encoding {
                assert!(matches!(error, JournalError::EvidenceKeyEncoding(_)));
            } else {
                assert!(matches!(error, JournalError::EvidenceKeyIdentity(_)));
            }
            writer.delete(EVIDENCE_TABLE, invalid).unwrap();
        }
        writer
            .put(EVIDENCE_TABLE, &key(stored), b"changed")
            .unwrap();
        let error = visit_evidence(&writer, &bounds, |_, _| {
            panic!("altered content was visited")
        })
        .unwrap_err();
        assert!(matches!(error,
            JournalError::EvidenceFile(precision_project_format::EvidenceFileError::Digest { address })
                if address == stored));
    }

    #[test]
    fn evidence_bytes_are_added_once_and_a_different_content_at_an_address_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
        let stored = address(b"evidence");
        let mut writer = store.write().unwrap();
        assert!(add_evidence(&mut writer, stored, b"bytes").unwrap());
        assert!(!add_evidence(&mut writer, stored, b"bytes").unwrap());
        assert!(matches!(
            add_evidence(&mut writer, stored, b"other bytes"),
            Err(JournalError::EvidenceBytesDiffer { address }) if address == stored
        ));
        writer.commit().unwrap();
        let reader = store.read().unwrap();
        assert_eq!(
            reader
                .get(EVIDENCE_TABLE, stored.identity().to_string().as_bytes())
                .unwrap(),
            Some(b"bytes".to_vec())
        );
    }
}
