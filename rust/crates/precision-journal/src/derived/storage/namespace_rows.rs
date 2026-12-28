use precision_binary_model::InputIdentityHasher;
#[cfg(test)]
use precision_claims::{NamespaceId, NativeQualification};
#[cfg(test)]
use precision_project_format::{encode_identity, encode_record};
#[cfg(test)]
use serde::Serialize;

#[cfg(test)]
use super::kind_counts::KindCounts;
#[cfg(test)]
use super::row::Row;
#[cfg(test)]
use super::{NamespaceHeader, RowKind, keys};
#[cfg(test)]
use crate::derived::{DerivedError, DerivedNamespace};
#[cfg(test)]
use crate::schema::FamilyRole;

/// Constructed namespace metadata with its logical item and index frames for digest calculation.
#[cfg(test)]
pub(crate) fn namespace_parts(
    namespace: NamespaceId,
    held: &DerivedNamespace,
) -> Result<(NamespaceHeader, Vec<Row>), DerivedError> {
    let mut items = Vec::new();
    let mut indexes = Vec::new();
    let mut counts = KindCounts {
        claims: 0,
        reads: 0,
        references: 0,
        return_reads: 0,
        return_queries: 0,
        refusals: 0,
    };
    for claim in &held.claims {
        let identity = claim.id();
        let element = encode_identity(&claim.content().element())?;
        items.push(Row::new(
            FamilyRole::Items,
            keys::item_key(namespace, RowKind::Claim, identity.digest()),
            encode_record(claim)?,
        ));
        indexes.push(Row::new(
            FamilyRole::Owners,
            keys::owner_key(identity, namespace),
            Vec::new(),
        ));
        indexes.push(Row::new(
            FamilyRole::Elements,
            keys::element_key(&element, namespace, identity),
            Vec::new(),
        ));
        counts.claims += 1;
    }
    counts.reads = push_ordinals(
        &mut items,
        namespace,
        RowKind::Read,
        held.reads.observations(),
    )?;
    let mapping = held
        .qualification
        .as_ref()
        .map(|qualification: &NativeQualification| qualification.mapping);
    if let Some(qualification) = &held.qualification {
        counts.references = push_ordinals(
            &mut items,
            namespace,
            RowKind::Reference,
            &qualification.references,
        )?;
        counts.return_reads = push_ordinals(
            &mut items,
            namespace,
            RowKind::ReturnRead,
            &qualification.return_reads,
        )?;
        counts.return_queries = push_ordinals(
            &mut items,
            namespace,
            RowKind::ReturnQuery,
            &qualification.return_queries,
        )?;
        counts.refusals = push_ordinals(
            &mut items,
            namespace,
            RowKind::Refusal,
            &qualification.refusals,
        )?;
    }
    let content_digest = content_digest(items.iter().map(|row| (row.key(), row.value())));
    let bytes = edition_row_bytes(items.iter().chain(&indexes))?;
    let header = NamespaceHeader {
        recipe: held.recipe.clone(),
        state: held.state.clone(),
        read_revision: held.read_revision,
        mapping,
        evidence: held.evidence,
        bytes,
        memory: super::super::namespace_memory(held)?,
        counts,
        content_digest,
        confirmed_content_digest: if held.read_revision.is_some()
            && !matches!(
                held.state,
                crate::NamespaceState::Pending {
                    cause: crate::PendingCause::BaselineUnavailable { .. }
                }
            ) {
            Some(content_digest)
        } else {
            None
        },
    };
    let mut rows = vec![header_row(namespace, &header)?];
    rows.extend(items);
    rows.extend(indexes);
    Ok((header, rows))
}

/// Bytes of `rows` once their keys name a complete edition.
#[cfg(test)]
fn edition_row_bytes<'row>(mut rows: impl Iterator<Item = &'row Row>) -> Result<u64, DerivedError> {
    use super::super::accounting::add;

    let edition_key_bytes =
        (super::editions::location::EDITION_KEY_BYTES - keys::NAMESPACE_KEY_LEN) as u64;
    rows.try_fold(0_u64, |total, row| {
        let physical_key_bytes = add(row.key().len() as u64, edition_key_bytes)?;
        add(total, add(physical_key_bytes, row.value().len() as u64)?)
    })
}

/// Row of a namespace header.
#[cfg(test)]
pub(crate) fn header_row(
    namespace: NamespaceId,
    header: &NamespaceHeader,
) -> Result<Row, DerivedError> {
    Ok(Row::new(
        FamilyRole::Namespaces,
        keys::namespace_key(namespace),
        encode_record(header)?,
    ))
}

/// Writes one item row per value, keyed by its ordinal, and returns how many were written.
#[cfg(test)]
fn push_ordinals<T: Serialize>(
    items: &mut Vec<Row>,
    namespace: NamespaceId,
    kind: RowKind,
    values: &[T],
) -> Result<u64, DerivedError> {
    for (index, value) in values.iter().enumerate() {
        items.push(Row::new(
            FamilyRole::Items,
            keys::item_key(namespace, kind, &keys::ordinal(index)),
            encode_record(value)?,
        ));
    }
    Ok(u64::try_from(values.len()).unwrap_or(u64::MAX))
}

/// Digest of the item rows in key order, each key and value framed by its length.
#[cfg(test)]
pub(crate) fn content_digest<'a>(
    rows: impl IntoIterator<Item = (&'a [u8], &'a [u8])>,
) -> precision_binary_model::InputIdentity {
    let mut digest = RowsDigest::new();
    for (key, value) in rows {
        digest.update(key, value);
    }
    digest.finish()
}

/// The content digest of a namespace's item rows, taken one row at a time in key order.
///
/// Each row frames its key and value by length.
pub(crate) struct RowsDigest(InputIdentityHasher);

impl RowsDigest {
    /// A digest of no rows.
    pub(crate) fn new() -> Self {
        Self(InputIdentityHasher::new())
    }

    /// Adds the next row in key order.
    #[cfg(test)]
    pub(crate) fn update(&mut self, key: &[u8], value: &[u8]) {
        self.update_parts(&[key], value);
    }

    /// Adds one logical key from borrowed segments and its original stored value.
    pub(crate) fn update_parts<const N: usize>(&mut self, key: &[&[u8]; N], value: &[u8]) {
        self.begin_row_parts(key, u64::try_from(value.len()).unwrap_or(u64::MAX));
        self.write_value(value);
    }

    /// Starts one logical row frame before its exactly measured canonical value fragments.
    pub(crate) fn begin_row_parts<const N: usize>(&mut self, key: &[&[u8]; N], value_length: u64) {
        let length = key.iter().fold(0_u64, |length, part| {
            length.saturating_add(u64::try_from(part.len()).unwrap_or(u64::MAX))
        });
        self.0.update(&length.to_be_bytes());
        for part in key {
            self.0.update(part);
        }
        self.0.update(&value_length.to_be_bytes());
    }

    /// Adds the next original canonical value fragment of the current row.
    fn write_value(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The digest of the rows added.
    pub(crate) fn finish(self) -> precision_binary_model::InputIdentity {
        self.0.finish()
    }
}

impl precision_project_format::EmissionSink for RowsDigest {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), precision_project_format::EmissionError> {
        self.write_value(bytes);
        Ok(())
    }
}
