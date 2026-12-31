use std::ops::ControlFlow;

use crate::cache::{CacheError, CacheKey, CacheWriteOutcome};
use crate::constants::{
    CACHE_RESULTS_TABLE, CACHE_SCAN_PAGE_SIZE, CACHE_STAMPS_TABLE, DAMAGED_STAMP_DOMAIN,
};
use crate::{Journal, JournalError, Sequence};
use precision_binary_model::{InputIdentity, InputIdentityHasher};
use precision_project_format::{RecordError, decode_record, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use serde::{Deserialize, Serialize};

/// The input witness and catalogue identify the request. The digest identifies the bytes actually published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CacheRowStamp {
    // Older, unsealed rows are misses. Their stamp still participates in eviction and write order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<InputIdentity>,
    incarnation: InputIdentity,
    witness: InputIdentity,
    written: Sequence,
}

impl CacheRowStamp {
    /// A legacy stamp alone cannot attest to the stored bytes.
    fn answers(&self, key: &CacheKey) -> bool {
        self.content.is_some()
            && self.incarnation == key.incarnation()
            && self.witness == key.witness()
    }

    /// The namespace and this publication, independently of any later damage to its payload.
    fn identity(&self, namespace: &[u8]) -> InputIdentity {
        let mut hash = InputIdentityHasher::new();
        hash.update(self.incarnation.digest());
        hash.update(self.witness.digest());
        hash.update(&self.written.get().to_be_bytes());
        if let Some(content) = self.content {
            hash.update(content.digest());
        }
        hash.update(namespace);
        hash.finish()
    }
}

/// What the stamp table holds for one namespace.
struct StampRow {
    /// Identity a refusal names and a discard matches.
    publication: InputIdentity,
    /// Bytes of the stored record.
    length: usize,
    /// The stamp, or why the stored bytes are none.
    stamp: Result<CacheRowStamp, RecordError>,
}

impl StampRow {
    fn read(namespace: &[u8], bytes: &[u8]) -> Self {
        let stamp = decode_record::<CacheRowStamp>(bytes);
        let publication = match &stamp {
            Ok(stamp) => stamp.identity(namespace),
            Err(_) => damaged_identity(namespace, bytes),
        };
        Self {
            publication,
            length: bytes.len(),
            stamp,
        }
    }

    /// Whether a refusal can name this row: an unsealed stamp attests nothing and its row is only a miss.
    fn refusable(&self) -> bool {
        !matches!(&self.stamp, Ok(stamp) if stamp.content.is_none())
    }
}

/// A stamp that does not decode has no field to name it by, only its namespace and its own bytes.
fn damaged_identity(namespace: &[u8], bytes: &[u8]) -> InputIdentity {
    let mut hash = InputIdentityHasher::new();
    hash.update(DAMAGED_STAMP_DOMAIN);
    hash.update(InputIdentity::of_content(namespace).digest());
    hash.update(bytes);
    hash.finish()
}

/// Bytes and write order verified against the stamp in the same store view.
pub(super) struct CachedRow<'a> {
    pub(super) publication: InputIdentity,
    pub(super) content: InputIdentity,
    pub(super) written: Sequence,
    pub(super) payload: &'a [u8],
}

/// The row that answers a key: its namespace in the cache tables and its stamp.
struct Answering {
    namespace: Vec<u8>,
    stamp: CacheRowStamp,
    stamp_bytes: usize,
}

/// A stored row that may stay in the cache, with the bytes it occupies.
struct Retained {
    written: Sequence,
    namespace: Vec<u8>,
    bytes: u64,
}

impl<S: Store> Journal<S> {
    /// Analyzer payload whose stamp answers `key`, absent when none does or the payload is lost.
    /// A nested source stop returns `ControlFlow::Break` without a payload.
    ///
    /// # Errors
    /// Store failures, a damaged stamp beside its payload, catalogue reads and configured storage refusals.
    pub fn cached_result(
        &self,
        key: &CacheKey,
    ) -> Result<ControlFlow<(), Option<Vec<u8>>>, JournalError> {
        self.inspect_cached_row(key, |row| row.payload.to_vec())
    }

    /// Check the size and seal before letting a consumer copy or decode the borrowed payload.
    pub(super) fn inspect_cached_row<T>(
        &self,
        key: &CacheKey,
        mut inspect: impl FnMut(CachedRow<'_>) -> T,
    ) -> Result<ControlFlow<(), Option<T>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let ControlFlow::Continue(answering) = self.answering_stamp(&reader, key)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(Answering {
            namespace,
            stamp,
            stamp_bytes,
        }) = answering
        else {
            return Ok(ControlFlow::Continue(None));
        };
        let result = inspect_cached_report(&reader, &namespace, |payload| {
            self.bounds
                .check(
                    ResourceBound::DerivedCacheSize,
                    stored_row_size(&namespace, payload.len(), stamp_bytes)?,
                )
                .map_err(CacheError::from)?;
            let content = InputIdentity::of_content(payload);
            let publication = stamp.identity(&namespace);
            if stamp.content != Some(content) {
                return Err(CacheError::ContentMismatch {
                    publication,
                    content,
                });
            }
            Ok(inspect(CachedRow {
                publication,
                content,
                written: stamp.written,
                payload,
            }))
        })?
        .transpose()?;
        Ok(ControlFlow::Continue(result))
    }

    /// Place in the write order of the row that answers `key`, read from its stamp without its payload.
    ///
    /// # Errors
    /// Store failures, a damaged stamp beside its payload and catalogue reads.
    pub(crate) fn cached_order(
        &self,
        key: &CacheKey,
        content: InputIdentity,
    ) -> Result<ControlFlow<(), Option<Sequence>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        Ok(self
            .answering_stamp(&reader, key)?
            .map_continue(|answering| {
                answering
                    .filter(|row| row.stamp.content == Some(content))
                    .map(|row| row.stamp.written)
            }))
    }

    /// The row that answers `key` under the current catalogue.
    fn answering_stamp(
        &self,
        reader: &impl StoreRead,
        key: &CacheKey,
    ) -> Result<ControlFlow<(), Option<Answering>>, JournalError> {
        let ControlFlow::Continue((incarnation, _)) =
            crate::derived::read_catalog_stamp(reader, &self.bounds)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if incarnation != key.incarnation() {
            return Ok(ControlFlow::Continue(None));
        }
        let namespace = namespace_key(key)?;
        let Some(row) = read_stamp(reader, &namespace)? else {
            return Ok(ControlFlow::Continue(None));
        };
        match row.stamp {
            Ok(stamp) => Ok(ControlFlow::Continue(stamp.answers(key).then_some(
                Answering {
                    namespace,
                    stamp,
                    stamp_bytes: row.length,
                },
            ))),
            Err(source) => {
                let Some(content) = inspect_cached_report(reader, &namespace, |payload| {
                    self.bounds.check(
                        ResourceBound::DerivedCacheSize,
                        stored_row_size(&namespace, payload.len(), row.length)?,
                    )?;
                    Ok::<_, CacheError>(InputIdentity::of_content(payload))
                })?
                .transpose()?
                else {
                    // Without a payload there is nothing to refuse.
                    return Ok(ControlFlow::Continue(None));
                };
                let publication = row.publication;
                tracing::warn!(
                    %publication,
                    %content,
                    error = &source as &(dyn std::error::Error + 'static),
                    "the stamp of a stored report does not decode"
                );
                Err(CacheError::DamagedStamp {
                    publication,
                    content,
                    source,
                }
                .into())
            }
        }
    }

    /// Removes only the regenerable row matching a rejected publication and the bytes actually observed.
    ///
    /// A stamp that does not decode is matched by the identity its refusal gave it, over the stored stamp bytes.
    /// Other rows are not judged, whatever their state.
    ///
    /// The caller must supply both identities from the same refusal. A replacement, eviction or
    /// further change of the payload leaves the store intact and returns `false`.
    ///
    /// # Errors
    /// Storage, admission and commit failures. An uncertain commit never reports success.
    pub fn discard_cached_result(
        &self,
        publication: InputIdentity,
        content: InputIdentity,
    ) -> Result<ControlFlow<(), bool>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.writer_for_mutation()?;
        let mut located = None;
        writer.visit_range(
            CACHE_STAMPS_TABLE,
            std::ops::Bound::Unbounded,
            std::ops::Bound::Unbounded,
            &mut |namespace, bytes| {
                let row = StampRow::read(namespace, bytes);
                if row.publication != publication || !row.refusable() {
                    return ControlFlow::Continue(());
                }
                located = Some(stored_row_size(namespace, 0, row.length).and_then(|bytes| {
                    self.bounds.check(ResourceBound::DerivedCacheSize, bytes)?;
                    Ok(namespace.to_vec())
                }));
                ControlFlow::Break(())
            },
        )?;
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(namespace) = located.transpose()? else {
            return Ok(ControlFlow::Continue(false));
        };
        let matches =
            inspect_cached_report(&writer, &namespace, InputIdentity::of_content)? == Some(content);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if !matches {
            return Ok(ControlFlow::Continue(false));
        }
        delete_row(&mut writer, &namespace)?;
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        Ok(ControlFlow::Continue(true))
    }

    /// Publishes a derived payload under its stamp while the catalogue incarnation is current.
    ///
    /// Cache writes create no canonical edit, undo entry, checkpoint or change event.
    /// Rows of another catalogue incarnation are removed; when the cache bounds are full, the oldest rows are evicted.
    /// A damaged row of another namespace stays among the oldest and counts for the space it takes.
    /// A nested source stop returns `ControlFlow::Break` before commit.
    ///
    /// # Errors
    /// Store failures, a payload above the size bound, and uncertain durable commits.
    pub fn cache_result(
        &self,
        key: &CacheKey,
        payload: &[u8],
    ) -> Result<ControlFlow<(), CacheWriteOutcome>, JournalError> {
        self.cache_result_checked(key, payload, None)
    }

    /// Publishes a host-accepted payload under its actual producing execution.
    ///
    /// The original producer and enclosing guards remain live inside the writer.
    /// A nested source stop returns `ControlFlow::Break` before commit.
    ///
    /// # Errors
    /// Original execution refusal, storage admission, stale metadata or commit failure.
    pub fn cache_result_with_resources(
        &self,
        key: &CacheKey,
        payload: &[u8],
        resources: &crate::PublicationResources<'_>,
    ) -> Result<ControlFlow<(), CacheWriteOutcome>, JournalError> {
        self.cache_result_checked(key, payload, Some(resources))
    }

    fn cache_result_checked(
        &self,
        key: &CacheKey,
        payload: &[u8],
        resources: Option<&crate::PublicationResources<'_>>,
    ) -> Result<ControlFlow<(), CacheWriteOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.writer_for_mutation()?;
        let ControlFlow::Continue(outcome) =
            stage_cache_result(&mut writer, key, payload, &self.bounds, resources)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if matches!(outcome, CacheWriteOutcome::Stored) {
            writer
                .commit()
                .map_err(|source| JournalError::CommitUncertain {
                    sequence: None,
                    source,
                })?;
        }
        Ok(ControlFlow::Continue(outcome))
    }
}

/// Stages cache rows in the caller's uncommitted writer.
#[tracing::instrument(level = "info", skip_all, err)]
pub(super) fn stage_cache_result(
    writer: &mut impl StoreWriter,
    key: &CacheKey,
    payload: &[u8],
    bounds: &ResourceBounds,
    resources: Option<&crate::PublicationResources<'_>>,
) -> Result<ControlFlow<(), CacheWriteOutcome>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    validate_resources(resources)?;
    let ControlFlow::Continue((current, _)) = crate::derived::read_catalog_stamp(writer, bounds)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if key.incarnation() != current {
        return Ok(ControlFlow::Continue(CacheWriteOutcome::StaleIncarnation {
            current,
        }));
    }
    let namespace = namespace_key(key)?;
    let content = InputIdentity::of_content(payload);
    if let Some(StampRow {
        stamp: Ok(existing),
        ..
    }) = read_stamp(writer, &namespace)?
        && existing.answers(key)
        && existing.content == Some(content)
        && inspect_cached_report(writer, &namespace, |current| current == payload)? == Some(true)
    {
        validate_resources(resources)?;
        return Ok(ControlFlow::Continue(CacheWriteOutcome::Unchanged));
    }
    let stamp = admit(writer, &namespace, payload.len(), content, key, bounds)?;
    writer.put(CACHE_RESULTS_TABLE, &namespace, payload)?;
    writer.put(
        CACHE_STAMPS_TABLE,
        &namespace,
        &encode_record(&stamp).map_err(CacheError::StampEncoding)?,
    )?;
    validate_resources(resources)?;
    Ok(ControlFlow::Continue(CacheWriteOutcome::Stored))
}

fn validate_resources(
    resources: Option<&crate::PublicationResources<'_>>,
) -> Result<(), JournalError> {
    if let Some(resources) = resources {
        resources.validate_execution()?;
    }
    Ok(())
}

fn namespace_key(key: &CacheKey) -> Result<Vec<u8>, CacheError> {
    encode_record(key.identity()).map_err(CacheError::NamespaceEncoding)
}

/// Keep the report borrowed for reads and cache maintenance alike.
fn inspect_cached_report<T>(
    reader: &impl StoreRead,
    namespace: &[u8],
    inspect: impl FnMut(&[u8]) -> T,
) -> Result<Option<T>, JournalError> {
    crate::tables::inspect_value(reader, CACHE_RESULTS_TABLE, namespace, inspect)
}

fn read_stamp(reader: &impl StoreRead, namespace: &[u8]) -> Result<Option<StampRow>, JournalError> {
    crate::tables::inspect_value(reader, CACHE_STAMPS_TABLE, namespace, |bytes| {
        StampRow::read(namespace, bytes)
    })
}

fn add_size(current: u64, additional: u64) -> Result<u64, CacheError> {
    current
        .checked_add(additional)
        .ok_or(CacheError::AccountingOverflow {
            current,
            additional,
        })
}

/// Bytes one stored row occupies: its namespace key in the stamp and payload tables, its stamp and its payload.
fn stored_row_size(
    namespace: &[u8],
    payload_bytes: usize,
    stamp_bytes: usize,
) -> Result<u64, CacheError> {
    [namespace.len(), namespace.len(), stamp_bytes, payload_bytes]
        .into_iter()
        .try_fold(0, |current, additional| {
            add_size(current, u64::try_from(additional).unwrap_or(u64::MAX))
        })
}

/// Removes the rows of other namespaces that can never answer again.
/// Returns the highest write order stored and the rows that may stay.
///
/// A damaged stamp gives no write order and no incarnation.
/// Its row stays, with the space it takes, as the oldest.
fn sweep_rows(
    writer: &mut impl StoreWriter,
    namespace: &[u8],
    key: &CacheKey,
) -> Result<(Sequence, Vec<Retained>), JournalError> {
    let mut highest_written = Sequence::NONE;
    let mut retained = Vec::new();
    let mut start = Vec::new();
    loop {
        let page = writer.scan_from(CACHE_STAMPS_TABLE, &start, CACHE_SCAN_PAGE_SIZE)?;
        let Some(last) = page.last() else {
            break;
        };
        start = last.key().to_vec();
        start.push(0);
        for row in page {
            let other = StampRow::read(row.key(), row.value());
            if let Ok(stamp) = &other.stamp {
                highest_written = highest_written.max(stamp.written);
            }
            if row.key() == namespace {
                continue;
            }
            let Some(payload_bytes) = inspect_cached_report(writer, row.key(), <[u8]>::len)? else {
                delete_row(writer, row.key())?;
                continue;
            };
            let written = match &other.stamp {
                Ok(stamp) if stamp.incarnation == key.incarnation() => stamp.written,
                Ok(_) => {
                    delete_row(writer, row.key())?;
                    continue;
                }
                Err(source) => {
                    tracing::warn!(
                        publication = %other.publication,
                        error = source as &(dyn std::error::Error + 'static),
                        "a derived cache row with a damaged stamp is kept among the oldest rows"
                    );
                    Sequence::NONE
                }
            };
            retained.push(Retained {
                written,
                namespace: row.key().to_vec(),
                bytes: stored_row_size(row.key(), payload_bytes, other.length)?,
            });
        }
    }
    Ok((highest_written, retained))
}

/// Makes room for the row of `key` and returns its stamp.
///
/// Rows of another incarnation and rows without payload are removed.
/// The newest other rows are kept while they and the new row fit the cache bounds.
/// Every other row is evicted, logged with its identity and the bound it exceeded.
fn admit(
    writer: &mut impl StoreWriter,
    namespace: &[u8],
    payload_bytes: usize,
    content: InputIdentity,
    key: &CacheKey,
    bounds: &ResourceBounds,
) -> Result<CacheRowStamp, JournalError> {
    let (highest_written, mut retained) = sweep_rows(writer, namespace, key)?;
    // The last write order is shared rather than refused: a held report must also match the stored content.
    let written = highest_written.next().unwrap_or(highest_written);
    let stamp = CacheRowStamp {
        content: Some(content),
        incarnation: key.incarnation(),
        witness: key.witness(),
        written,
    };
    let stamp_bytes = encode_record(&stamp)
        .map_err(CacheError::StampEncoding)?
        .len();
    let mut bytes = stored_row_size(namespace, payload_bytes, stamp_bytes)?;
    let mut count = 1;
    bounds
        .check(ResourceBound::DerivedCacheSize, bytes)
        .map_err(CacheError::from)?;
    bounds
        .check(ResourceBound::DerivedCacheCount, count)
        .map_err(CacheError::from)?;
    retained.sort_by_key(|row| std::cmp::Reverse(row.written));
    for row in retained {
        let next_bytes = add_size(bytes, row.bytes)?;
        let next_count = count
            .checked_add(1)
            .ok_or(CacheError::CountOverflow { current: count })?;
        let size_bound = bounds.check(ResourceBound::DerivedCacheSize, next_bytes);
        let count_bound = bounds.check(ResourceBound::DerivedCacheCount, next_count);
        if size_bound.is_ok() && count_bound.is_ok() {
            bytes = next_bytes;
            count = next_count;
            continue;
        }
        let exceeded = if size_bound.is_err() {
            ResourceBound::DerivedCacheSize
        } else {
            ResourceBound::DerivedCacheCount
        };
        tracing::info!(
            identity = %InputIdentity::of_content(&row.namespace),
            written = row.written.get(),
            bound = ?exceeded,
            "derived cache row evicted to admit a newer row within the cache bounds"
        );
        delete_row(writer, &row.namespace)?;
    }
    Ok(stamp)
}

fn delete_row(writer: &mut impl StoreWriter, namespace: &[u8]) -> Result<(), JournalError> {
    writer.delete(CACHE_RESULTS_TABLE, namespace)?;
    writer.delete(CACHE_STAMPS_TABLE, namespace)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_propagates_through_cache_read_and_publication() {
        use crate::cache::CacheConfiguration;
        use precision_claims::{Producer, ProducerName, ProducerVersion};

        let (_directory, journal) = crate::derived::test_project();
        let producer = Producer::builder()
            .name(ProducerName::new("cache-stop-test").unwrap())
            .version(ProducerVersion::new("1.0.0").unwrap())
            .build();
        let input = InputIdentity::of_content(b"cache-stop-input");
        let witness = InputIdentity::of_content(b"cache-stop-witness");
        let ControlFlow::Continue(key) = journal
            .cache_key(
                input,
                &producer,
                CacheConfiguration::of(b"cache-stop"),
                witness,
            )
            .unwrap()
        else {
            panic!("cache key projection stopped");
        };
        let before = precision_fixtures::read_table_rows(&journal.store.read().unwrap());
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(journal.cached_result(&key).unwrap().is_break());
            assert!(
                journal
                    .discard_cached_result(input, witness)
                    .unwrap()
                    .is_break()
            );
            assert!(journal.cache_result(&key, b"payload").unwrap().is_break());
            assert!(
                journal
                    .cache_key(
                        input,
                        &producer,
                        CacheConfiguration::of(b"cache-stop"),
                        witness
                    )
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        assert_eq!(
            journal.cached_result(&key).unwrap(),
            ControlFlow::Continue(None)
        );
        assert_eq!(
            precision_fixtures::read_table_rows(&journal.store.read().unwrap()),
            before
        );
    }

    #[test]
    fn staged_cache_eviction_and_insertion_disappear_without_commit() {
        use crate::cache::CacheConfiguration;
        use precision_claims::{Producer, ProducerName, ProducerVersion};
        let (_directory, mut journal) = crate::derived::test_project();
        journal.bounds = ResourceBounds::builder().derived_cache_count(1).build();
        let producer = Producer::builder()
            .name(ProducerName::new("cache-stage-test").unwrap())
            .version(ProducerVersion::new("1.0.0").unwrap())
            .build();
        let input = InputIdentity::of_content(b"cache-stage-input");
        let witness = InputIdentity::of_content(b"cache-stage-witness");
        let key = |configuration| {
            let ControlFlow::Continue(key) = journal
                .cache_key(
                    input,
                    &producer,
                    CacheConfiguration::of(configuration),
                    witness,
                )
                .unwrap()
            else {
                panic!("cache key projection stopped");
            };
            key
        };
        let old = key(b"old");
        let new = key(b"new");
        assert!(matches!(
            journal.cache_result(&old, b"retained").unwrap(),
            ControlFlow::Continue(CacheWriteOutcome::Stored)
        ));
        let mut writer = journal.writer_for_mutation().unwrap();
        assert!(matches!(
            stage_cache_result(&mut writer, &new, b"candidate", &journal.bounds, None).unwrap(),
            ControlFlow::Continue(CacheWriteOutcome::Stored)
        ));
        assert!(
            writer
                .get(CACHE_RESULTS_TABLE, &namespace_key(&old).unwrap())
                .unwrap()
                .is_none()
        );
        assert_eq!(
            writer
                .get(CACHE_RESULTS_TABLE, &namespace_key(&new).unwrap())
                .unwrap()
                .as_deref(),
            Some(b"candidate".as_slice())
        );
        drop(writer);
        let ControlFlow::Continue(retained) = journal.cached_result(&old).unwrap() else {
            panic!("cache read stopped");
        };
        assert_eq!(retained.as_deref(), Some(b"retained".as_slice()));
        assert_eq!(
            journal.cached_result(&new).unwrap(),
            ControlFlow::Continue(None)
        );
    }

    #[test]
    fn stored_row_size_counts_both_namespace_keys_the_stamp_and_the_payload() {
        let stamp = CacheRowStamp {
            content: Some(InputIdentity::of_content(b"content")),
            incarnation: InputIdentity::of_content(b"incarnation"),
            witness: InputIdentity::of_content(b"witness"),
            written: Sequence::new(1),
        };
        let stamp_bytes = encode_record(&stamp).unwrap().len();
        assert_eq!(
            stored_row_size(b"key", 7, stamp_bytes).unwrap(),
            3 + 3 + u64::try_from(stamp_bytes).unwrap() + 7
        );
        assert!(matches!(
            add_size(u64::MAX, 1),
            Err(CacheError::AccountingOverflow { .. })
        ));
    }

    #[test]
    fn a_stamp_round_trips_through_its_record_encoding() {
        let stamp = CacheRowStamp {
            content: Some(InputIdentity::of_content(b"content")),
            incarnation: InputIdentity::of_content(b"incarnation"),
            witness: InputIdentity::of_content(b"witness"),
            written: Sequence::new(u64::MAX),
        };
        let bytes = encode_record(&stamp).unwrap();
        assert_eq!(decode_record::<CacheRowStamp>(&bytes).unwrap(), stamp);
    }
}
