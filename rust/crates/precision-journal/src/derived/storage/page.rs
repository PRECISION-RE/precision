//! Bounded page reads of the derived rows: each page is one range scan of one key prefix and costs what it returns.
//!
//! A page's cursor is the full key of its last row, so the next page starts strictly after it. Namespace order is
//! the order of the route directory; a page of one namespace is read in the family its route names, and a page of
//! an index merges the active families in key order.

use precision_claims::{ClaimId, NamespaceId};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBounds, RunAttestation};
use precision_store::{KeyValue, StoreRead, TableName};
use std::ops::ControlFlow;

use super::catalog_identity::SoleMetadata;
use super::generation::{ActiveFamilies, RowRoute, require_routed_to, visit_routes_after};
use super::merge::merge_by_key;
use super::{NamespaceHeader, keys};
use crate::JournalError;
use crate::derived::{DerivedError, FamilyTables};

/// Entries of `table` whose keys start with `prefix`, strictly after `after` and at most `limit`, in key order.
///
/// `after`, when given, is a full key that starts with `prefix`; a key outside the prefix is refused.
/// Keys of one prefix are contiguous, so the first key past the prefix ends the page.
pub(crate) fn page_below(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8],
    after: Option<&[u8]>,
    limit: usize,
) -> Result<Vec<KeyValue>, JournalError> {
    let start = match after {
        None => prefix.to_vec(),
        Some(key) if key.starts_with(prefix) => successor(key),
        Some(_) => return Err(DerivedError::NonCanonical.into()),
    };
    let entries = reader
        .scan_from(table, &start, limit)?
        .into_iter()
        .take_while(|entry| entry.key().starts_with(prefix))
        .collect();
    Ok(entries)
}

/// The least key that sorts after `key`: the key with a zero byte appended.
fn successor(key: &[u8]) -> Vec<u8> {
    let mut next = key.to_vec();
    next.push(0);
    next
}

/// Verified namespaces of one page, each with its header and its producing attestation.
type HeaderPage = Vec<(NamespaceId, NamespaceHeader, Option<RunAttestation>)>;

/// Verified namespace headers strictly after `after`, skipping held metadata without ending the page.
///
/// # Errors
/// Route damage, stored header damage and store failures.
pub(crate) fn header_page(
    reader: &impl StoreRead,
    after: Option<NamespaceId>,
    limit: usize,
    bounds: &ResourceBounds,
    sole: Option<SoleMetadata>,
) -> Result<ControlFlow<(), HeaderPage>, JournalError> {
    enum PageStop {
        Full,
        Source,
    }

    let memory = ScopedMemory::new(bounds);
    let families = ActiveFamilies::read(reader)?;
    let mut headers = Vec::new();
    if limit == 0 {
        return Ok(ControlFlow::Continue(headers));
    }

    let stable = reader.has_stable_read_view();
    let walked = visit_routes_after(
        reader,
        after,
        &memory,
        &|| Ok(()),
        |namespace, generation, residency| {
            let tables =
                families
                    .tables_of(generation)
                    .ok_or(DerivedError::RouteToInactiveFamily {
                        namespace,
                        generation: generation.get(),
                    })?;
            let read = super::editions::NamespaceRead::builder()
                .namespace(&namespace)
                .tables(tables)
                .memory(&memory)
                .build();
            let header = if stable {
                let proved = if sole.is_some() {
                    super::editions::read_censused_header(reader, tables, &namespace)?
                } else {
                    ControlFlow::Continue(None)
                };
                match proved {
                    ControlFlow::Continue(None) => read.read_header(reader, residency)?,
                    ready => ready,
                }
            } else {
                let ControlFlow::Continue(assessment) = read.assess(reader)? else {
                    return Ok(ControlFlow::Break(PageStop::Source));
                };
                let admitted = assessment.metadata_verified();
                drop(assessment);
                if admitted {
                    super::editions::read_namespace_metadata(reader, tables, namespace, &memory)?
                        .map_continue(|header| Some((header, None)))
                } else {
                    ControlFlow::Continue(None)
                }
            };
            let ControlFlow::Continue(header) = header else {
                return Ok(ControlFlow::Break(PageStop::Source));
            };
            if let Some((header, attestation)) = header {
                headers.push((namespace, header, attestation));
            }
            if headers.len() == limit {
                Ok(ControlFlow::Break(PageStop::Full))
            } else {
                Ok(ControlFlow::Continue(()))
            }
        },
    )?;
    match walked {
        ControlFlow::Break(()) | ControlFlow::Continue(ControlFlow::Break(PageStop::Source)) => {
            return Ok(ControlFlow::Break(()));
        }
        ControlFlow::Continue(ControlFlow::Continue(()) | ControlFlow::Break(PageStop::Full)) => {}
    }
    if !stable {
        for (namespace, _, attestation) in &mut headers {
            let ControlFlow::Continue(producing) =
                crate::derived::read_attestation_of(reader, *namespace, bounds)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            *attestation = producing;
        }
    }
    Ok(crate::derived::projection_entry()?.map_continue(|()| headers))
}

/// Namespaces that hold `claim`, strictly after `after`, in namespace key order.
///
/// Each active family contributes at most `limit` rows and the families are merged in key order, so the page does
/// not depend on which family holds which namespace. A row whose namespace routes to another family is refused.
pub(crate) fn owner_page(
    reader: &(impl StoreRead + ?Sized),
    claim: ClaimId,
    after: Option<NamespaceId>,
    limit: usize,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Vec<NamespaceId>>, JournalError> {
    use super::editions::index_key::EditionIndexKey;
    use super::stored_row::row_failure;
    let memory = ScopedMemory::new(bounds);
    let families = ActiveFamilies::read(reader)?;
    let prefix = claim.digest().to_vec();
    let mut cursor = after.map(|namespace| {
        let mut key = keys::owner_key(claim, namespace);
        key.extend_from_slice(&[u8::MAX; keys::NAMESPACE_KEY_LEN]);
        key
    });
    let mut found = Vec::new();
    // A row of a fenced namespace is skipped, so the page is filled from the rows after it rather than cut short.
    while found.len() < limit {
        let wanted = limit - found.len();
        let mut lists = Vec::new();
        for tables in &families {
            let rows = page_below(reader, tables.owners()?, &prefix, cursor.as_deref(), wanted)?;
            lists.push(rows.into_iter().map(|row| (tables, row)).collect());
        }
        let merged = merge_by_key(
            lists,
            |(_, row): &(&FamilyTables, KeyValue)| row.key(),
            wanted,
        );
        let Some((_, last)) = merged.last() else {
            break;
        };
        cursor = Some(last.key().to_vec());
        let exhausted = merged.len() < wanted;
        for (tables, entry) in merged {
            let (source, index) = EditionIndexKey::read_owner(entry.key()).map_err(row_failure)?;
            EditionIndexKey::require_empty_value(entry.value()).map_err(row_failure)?;
            index.require_claim(claim).map_err(row_failure)?;
            let namespace = source.namespace;
            if require_routed_to(reader, namespace, tables)? == RowRoute::Routed {
                let ControlFlow::Continue(observed) =
                    super::editions::index_is_observed(reader, tables, source, &memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if observed {
                    found.push(namespace);
                }
            }
        }
        if exhausted {
            break;
        }
    }
    Ok(ControlFlow::Continue(found))
}
