use std::{cell::Cell, ops::ControlFlow};

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_resource_bounds::{ResourceAdmission, ResourceBounds};
use precision_store::StoreRead;
use precision_wire_model::{NodeVisitor, WireNode, WireValue, projection_checkpoint};

use super::super::accounting::add;
#[cfg(test)]
use super::super::storage::NamespaceHeader;
use super::super::storage::stored_row::row_failure;
#[cfg(test)]
use super::super::storage::stored_row::with_row;
use super::super::storage::{
    ActiveFamilies, FamilyDirectory, NamespaceUnverified, ScopedFences, record_length_in,
    visit_namespace_lifecycle_sources, visit_routed_namespaces_until,
};
use super::error::LifecycleProjectionError;
use crate::JournalError;
use crate::derived::{DerivedError, FamilyTables};
#[cfg(test)]
use crate::derived::{NamespaceState, PendingCause};
use crate::schema::FamilyDescriptor;

const PRODUCER_PATH: &[&str] = &["recipe", "identity", "producer"];

// Canonical NamespaceState::Pending with an UnavailableProducer cause.
// Its producer is the only variable constituent of the stored envelope.
const UNAVAILABLE_PRODUCER_ENVELOPE_BYTES: u64 =
    (br#"{"cause":{"cause":"unavailable_producer","producer":"#.len()
        + br#"},"state":"pending"}"#.len()) as u64;

#[cfg(test)]
const LIFECYCLE_PROJECTION_BYTES: u64 = (size_of::<Option<HeaderLifecycle>>()
    + size_of::<Result<ControlFlow<(), Result<(), DerivedError>>, DerivedError>>())
    as u64;

/// Canonical lifecycle lengths without retained recipe metadata.
#[derive(Debug)]
pub(super) struct HeaderLifecycle {
    /// Canonical byte length of the actual lifecycle state.
    pub(super) slot: u64,
    /// Canonical byte length of the recipe's unavailable-producer state.
    pub(super) unavailable_producer: u64,
}

#[derive(Debug)]
struct ReservedHeaderLifecycle<'memory, 'resources, A: ResourceAdmission + ?Sized = ResourceBounds>
{
    lifecycle: HeaderLifecycle,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

#[derive(Default)]
struct LifecycleLengths {
    state: Cell<u64>,
    producer: Cell<u64>,
    state_observed: Cell<bool>,
    producer_observed: Cell<bool>,
}

impl LifecycleLengths {
    fn observe_state(&self, length: u64) {
        self.state.set(length);
        self.state_observed.set(true);
    }

    fn observe_producer(&self, length: u64) {
        self.producer.set(length);
        self.producer_observed.set(true);
    }
}

impl HeaderLifecycle {
    fn read_namespace<'memory, 'resources, A>(
        reader: &impl StoreRead,
        tables: &crate::derived::FamilyTables,
        namespace: &NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), ReservedHeaderLifecycle<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if reader.has_stable_read_view() {
            return Self::read_verified_namespace(reader, tables, namespace, memory, checkpoint);
        }
        let lengths = &LifecycleLengths::default();
        let read_state = move |context: &precision_wire_model::SourceContext<'_>,
                               value: &dyn WireValue| {
            let projected = precision_wire_model::try_project_in(context, value, &mut |node| {
                let ControlFlow::Continue(length) =
                    field_length(context, node, &["state"], memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                lengths.observe_state(length);
                Ok::<_, DerivedError>(ControlFlow::Continue(()))
            })
            .map_err(crate::derived::error::projection_failure)?;
            Ok(ControlFlow::from(projected))
        };
        let read_producer = move |context: &precision_wire_model::SourceContext<'_>,
                                  value: &dyn WireValue| {
            let projected = precision_wire_model::try_project_in(context, value, &mut |node| {
                let ControlFlow::Continue(length) =
                    field_length(context, node, PRODUCER_PATH, memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                lengths.observe_producer(length);
                Ok::<_, DerivedError>(ControlFlow::Continue(()))
            })
            .map_err(crate::derived::error::projection_failure)?;
            Ok(ControlFlow::from(projected))
        };
        let result = size_of::<HeaderLifecycle>();
        let custody = size_of::<ReservedHeaderLifecycle<'_, '_, A>>() - result;
        let reading = size_of::<LifecycleLengths>()
            + size_of_val(&read_state)
            + size_of_val(&read_producer)
            + size_of::<Result<ControlFlow<()>, JournalError>>();
        let finishing = size_of::<(u64, u64)>()
            + size_of::<Result<ControlFlow<(), HeaderLifecycle>, DerivedError>>();
        let admission = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
            + size_of::<Result<ControlFlow<()>, JournalError>>();
        // The source visitors fill plain length slots. The canonical counter
        // owns its own scratch, and the final lifecycle reuses those slots.
        let phase = reading.max(finishing);
        let preparing = phase.max(admission);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory.reserve((custody + preparing) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = reservation.map_err(Into::<DerivedError>::into)?;
        let retired = reservation.shrink((preparing - phase) as u64);
        debug_assert!(retired);
        let visited = visit_namespace_lifecycle_sources(
            reader,
            tables,
            namespace,
            &reservation,
            checkpoint,
            read_state,
            read_producer,
        )?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if !lengths.state_observed.get() || !lengths.producer_observed.get() {
            return Err(row_failure(LifecycleProjectionError::MissingRoot).into());
        }
        let (slot, producer) = (lengths.state.get(), lengths.producer.get());
        let retired = reservation.shrink((phase - finishing) as u64);
        debug_assert!(retired);
        let ControlFlow::Continue(lifecycle) = Self::from_lengths(slot, producer)? else {
            return Ok(ControlFlow::Break(()));
        };
        let retired = reservation.shrink((finishing - result) as u64);
        debug_assert!(retired);
        Ok(ControlFlow::Continue(ReservedHeaderLifecycle {
            lifecycle,
            _reservation: reservation,
        }))
    }

    fn read_verified_namespace<'memory, 'resources, A>(
        reader: &impl StoreRead,
        tables: &FamilyTables,
        namespace: &NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), ReservedHeaderLifecycle<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let result = size_of::<Self>();
        let custody = size_of::<ReservedHeaderLifecycle<'_, '_, A>>() - result;
        let reading =
            size_of::<Result<ControlFlow<(), Result<(u64, u64), JournalError>>, JournalError>>();
        let finishing =
            size_of::<(u64, u64)>() + size_of::<Result<ControlFlow<(), Self>, DerivedError>>();
        let admission = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
            + size_of::<Result<ControlFlow<()>, JournalError>>();
        let phase = reading.max(finishing);
        let preparing = phase.max(admission);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let admitted = memory.reserve((custody + preparing) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = admitted.map_err(Into::<DerivedError>::into)?;
        let retired = reservation.shrink((preparing - phase) as u64);
        debug_assert!(retired);
        // The receiving result remains empty until both source lengths return.
        let lengths = crate::derived::storage::with_metadata_source_in::<true, _, _, _>(
            reader,
            tables,
            namespace,
            crate::NamespaceSource::Observed,
            memory,
            checkpoint,
            (
                |source, checkpoint| source.verified_lifecycle_lengths(checkpoint),
                0,
                Some(&reservation),
            ),
        )?;
        let ControlFlow::Continue(lengths) = lengths else {
            return Ok(ControlFlow::Break(()));
        };
        let (state, producer) = lengths?;
        let retired = reservation.shrink((phase - finishing) as u64);
        debug_assert!(retired);
        let ControlFlow::Continue(lifecycle) = Self::from_lengths(state, producer)? else {
            return Ok(ControlFlow::Break(()));
        };
        let retired = reservation.shrink((finishing - result) as u64);
        debug_assert!(retired);
        Ok(ControlFlow::Continue(ReservedHeaderLifecycle {
            lifecycle,
            _reservation: reservation,
        }))
    }

    #[cfg(test)]
    fn read_source<'memory, 'resources, A>(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), ReservedHeaderLifecycle<'memory, 'resources, A>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if NamespaceHeader::validate_in(bytes, memory)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory
            .reserve(size_of::<ReservedHeaderLifecycle<'_, '_, A>>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let temporary = memory
            .reserve(LIFECYCLE_PROJECTION_BYTES)
            .map_err(Into::<DerivedError>::into)?;
        let mut projected = None;
        let outcome =
            with_row::<NamespaceHeader, DerivedError>(bytes, memory, |context, value| {
                let projection =
                    precision_wire_model::try_project_in(context, value, &mut |node| {
                        let ControlFlow::Continue(lifecycle) =
                            Self::project(context, node, memory)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        projected = Some(lifecycle);
                        Ok::<_, DerivedError>(ControlFlow::Continue(()))
                    })
                    .map_err(crate::derived::error::projection_failure)?;
                Ok(ControlFlow::from(projection))
            })?;
        let ControlFlow::Continue(outcome) = outcome else {
            return Ok(ControlFlow::Break(()));
        };
        outcome?;
        let lifecycle =
            projected.ok_or_else(|| row_failure(LifecycleProjectionError::MissingRoot))?;
        let reserved = ReservedHeaderLifecycle {
            lifecycle,
            _reservation: reservation,
        };
        drop(temporary);
        Ok(ControlFlow::Continue(reserved))
    }

    #[cfg(test)]
    fn project(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<ControlFlow<(), Self>, DerivedError> {
        let ControlFlow::Continue(slot) = field_length(context, node, &["state"], memory)? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(producer) = field_length(context, node, PRODUCER_PATH, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::from_lengths(slot, producer)
    }

    pub(super) fn from_lengths(
        slot: u64,
        producer: u64,
    ) -> Result<ControlFlow<(), Self>, DerivedError> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let unavailable_producer = add(producer, UNAVAILABLE_PRODUCER_ENVELOPE_BYTES)?;
        Ok(ControlFlow::Continue(Self {
            slot,
            unavailable_producer,
        }))
    }

    /// The lifecycle facts of `namespace`, absent when the pass memory cannot check its header or its attestation.
    ///
    /// # Errors
    /// Original non-scoped source or resource refusal.
    pub(super) fn verified(
        namespace: NamespaceId,
        projected: Result<&Self, DerivedError>,
    ) -> Result<Option<&Self>, JournalError> {
        match projected {
            Ok(lifecycle) => Ok(Some(lifecycle)),
            Err(refusal) if NamespaceUnverified::holds(&namespace, &refusal) => Ok(None),
            Err(refusal) => Err(refusal.into()),
        }
    }
}

/// Prepares lifecycle facts under a borrowed point guard and consumes them after its release.
///
/// # Errors
/// Original route, family, source, visitor or backend failure.
pub(super) fn visit_header_lifecycles(
    reader: &impl StoreRead,
    directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut visit: impl FnMut(
        NamespaceId,
        &FamilyTables,
        Result<&HeaderLifecycle, DerivedError>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    ActiveFamilies::with_directory_in(reader, directory, memory, checkpoint, |families| {
        ScopedFences::with_read_in(reader, memory, checkpoint, |fences| {
            let visited = visit_routed_namespaces_until(
                reader,
                families,
                fences,
                memory,
                checkpoint,
                |namespace, tables| {
                    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    match HeaderLifecycle::read_namespace(
                        reader, tables, &namespace, memory, checkpoint,
                    ) {
                        Ok(ControlFlow::Continue(reserved)) => {
                            visit(namespace, tables, Ok(&reserved.lifecycle))
                        }
                        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                        Err(JournalError::Derived(refusal)) => {
                            visit(namespace, tables, Err(refusal))
                        }
                        Err(other) => Err(other),
                    }
                },
            )?;
            Ok(visited.continue_value().unwrap_or(ControlFlow::Break(())))
        })
    })
}

fn field_length(
    context: &precision_wire_model::SourceContext<'_>,
    node: WireNode<'_>,
    path: &[&'static str],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<(), u64>, DerivedError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = memory.reserve(
        (size_of_val(&node)
            + size_of::<&[&str]>()
            + size_of::<&precision_wire_model::SourceContext<'_>>()
            + size_of::<Option<u64>>()
            + size_of::<ControlFlow<()>>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let Some((field, rest)) = path.split_first() else {
        return record_length_in(&BorrowedNode(node), memory)
            .map(ControlFlow::Continue)
            .map_err(|cause| match cause {
                DerivedError::RecordEmission(source) => row_failure(source),
                other => other,
            });
    };
    let WireNode::Object(object) = node else {
        return Err(row_failure(LifecycleProjectionError::NotObject { field }));
    };
    let mut measured = None;
    let fields = memory.reserve(
        (size_of::<&&str>()
            + size_of::<&[&str]>()
            + size_of::<&dyn precision_wire_model::WireObject>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _fields = fields.map_err(Into::<DerivedError>::into)?;
    let mut visit = |name: precision_wire_model::WireText<'_>, member: WireNode<'_>| {
        let ControlFlow::Continue(matched) = name
            .try_equals_in(field, context)
            .map_err(DerivedError::from)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if matched {
            let ControlFlow::Continue(length) = field_length(context, member, rest, memory)? else {
                return Ok(ControlFlow::Break(()));
            };
            measured = Some(length);
        }
        Ok::<_, DerivedError>(ControlFlow::Continue(()))
    };
    let visitor = memory.reserve(size_of_val(&visit) as u64);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _visitor = visitor.map_err(Into::<DerivedError>::into)?;
    let walked = precision_wire_model::try_visit_members_in(context, object, &mut visit)
        .map_err(crate::derived::error::projection_failure)?;
    if walked == precision_wire_model::Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    measured
        .map(ControlFlow::Continue)
        .ok_or_else(|| row_failure(LifecycleProjectionError::Missing { field }))
}

/// Scoped child forwarded only during canonical measurement.
#[derive(Debug)]
struct BorrowedNode<'node>(WireNode<'node>);

impl WireValue for BorrowedNode<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derived::usage::Envelope;
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use precision_store::Store;

    #[test]
    fn invalid_stored_field_keeps_its_record_emission_cause() {
        use precision_project_format::EmissionError;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let context = precision_wire_model::SourceContext::refusing();
        let failure =
            field_length(&context, WireNode::Unsigned(u64::MAX), &[], &memory).unwrap_err();
        let DerivedError::StoredRow(source) = failure else {
            panic!("stored field refusal must remain stored-row damage");
        };
        assert!(matches!(
            source.downcast_ref::<EmissionError>(),
            Some(EmissionError::UnsafeInteger {
                negative: false,
                magnitude: u64::MAX,
            })
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn lifecycle_field_preserves_prior_stop_before_shape_and_admission() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let context = precision_wire_model::SourceContext::refusing();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(
                field_length(&context, WireNode::Unsigned(0), &["state"], &memory)
                    .unwrap()
                    .is_break()
            );
            assert_eq!(memory.retained_bytes(), 0);
            Err::<(), _>(std::io::Error::other("original lifecycle stop"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original lifecycle stop")
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn lifecycle_source_matches_complete_owned_envelopes_with_escaped_producer_and_cycles() {
        let original = crate::derived::tests::support::stored_header();
        let mut text = serde_json::to_value(&original).unwrap();
        text["recipe"]["identity"]["producer"]["name"] = serde_json::json!("producer-\"é\"");
        text["recipe"]["identity"]["producer"]["version"] = serde_json::json!("version\\suffix");
        let mut header: NamespaceHeader = serde_json::from_value(text).unwrap();
        let envelope = Envelope::new().unwrap();
        let unavailable_producer =
            precision_project_format::encode_record(&NamespaceState::Pending {
                cause: PendingCause::UnavailableProducer {
                    producer: header.recipe.identity.producer().clone(),
                },
            })
            .unwrap()
            .len() as u64;
        let mut namespaces: Vec<_> = (0_u64..64)
            .map(|value| NamespaceId::new(InputIdentity::of_content(&value.to_be_bytes())))
            .collect();
        namespaces.sort_unstable();
        let states = [
            NamespaceState::Current,
            NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            },
            NamespaceState::Pending {
                cause: PendingCause::UnavailableProducer {
                    producer: header.recipe.identity.producer().clone(),
                },
            },
            NamespaceState::Pending {
                cause: PendingCause::Cycle { namespaces },
            },
        ];
        let bounds = ResourceBounds::default();
        for state in states {
            header.state = state;
            let bytes = precision_project_format::encode_record(&header).unwrap();
            let memory = ScopedMemory::new(&bounds);
            let reserved = HeaderLifecycle::read_source(&bytes, &memory)
                .unwrap()
                .continue_value()
                .expect("lifecycle projection must complete");
            assert_eq!(
                reserved.lifecycle.unavailable_producer,
                unavailable_producer
            );
            assert_eq!(memory.retained_bytes(), size_of_val(&reserved) as u64);
            for namespaces in [1, 2, 64] {
                let actual = envelope
                    .figure_from_slots(
                        reserved.lifecycle.slot,
                        reserved.lifecycle.unavailable_producer,
                        namespaces,
                    )
                    .unwrap();
                assert_eq!(actual, envelope.figure(&header, namespaces).unwrap());
                let measured = envelope
                    .with_figure(&header, namespaces, &memory, &mut || Ok(()), |planned| {
                        assert_eq!(planned, actual);
                        assert!(memory.retained_bytes() > size_of_val(&reserved) as u64);
                        Ok(())
                    })
                    .unwrap();
                assert!(measured.is_continue());
                assert_eq!(memory.retained_bytes(), size_of_val(&reserved) as u64);
            }
            drop(reserved);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn lifecycle_source_preserves_common_eligibility_and_other_resource_causes() {
        let header = crate::derived::tests::support::stored_header();
        let bytes = precision_project_format::encode_record(&header).unwrap();
        let recording = crate::derived::tests::support::RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: std::cell::Cell::new(0),
        };
        let shared = ScopedMemory::new(&recording);
        assert!(
            NamespaceHeader::validate_in(&bytes, &shared)
                .unwrap()
                .is_continue()
        );
        let peak = recording.peak.get();
        let restricted = crate::derived::tests::support::RecordingAdmission {
            bounds: ResourceBounds::builder()
                .pass_memory_bytes(peak - 1)
                .build(),
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&restricted);
        assert!(matches!(
            HeaderLifecycle::read_source(&bytes, &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            })) if limit == peak - 1 && attempted == peak
        ));
        assert_eq!(memory.retained_bytes(), 0);
        let complete_recording = crate::derived::tests::support::RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: std::cell::Cell::new(0),
        };
        let complete_memory = ScopedMemory::new(&complete_recording);
        let complete_sibling = complete_memory.reserve(32).unwrap();
        let complete = HeaderLifecycle::read_source(&bytes, &complete_memory)
            .unwrap()
            .continue_value()
            .expect("lifecycle projection must complete");
        assert_eq!(
            complete_memory.retained_bytes(),
            32 + size_of_val(&complete) as u64
        );
        drop(complete);
        assert_eq!(complete_memory.retained_bytes(), 32);
        drop(complete_sibling);
        assert_eq!(complete_memory.retained_bytes(), 0);
        let complete_peak = complete_recording.peak.get();
        assert!(complete_peak >= peak + 32);
        eprintln!(
            "common_header_workspace={peak} complete_lifecycle_workspace_with_sibling={complete_peak}"
        );
        let admitted = ResourceBounds::builder()
            .pass_memory_bytes(complete_peak)
            .build();
        let memory = ScopedMemory::new(&admitted);
        let sibling = memory.reserve(32).unwrap();
        let reserved = HeaderLifecycle::read_source(&bytes, &memory)
            .unwrap()
            .continue_value()
            .expect("lifecycle projection must complete");
        assert_eq!(memory.retained_bytes(), 32 + size_of_val(&reserved) as u64);
        drop(reserved);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
        let namespace = NamespaceId::new(InputIdentity::of_content(b"resource"));
        assert!(matches!(
            HeaderLifecycle::verified(
                namespace,
                Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 1,
                    attempted: 2,
                }))
            ),
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 1,
                    attempted: 2,
                }
            )))
        ));
    }

    #[test]
    fn all_usage_consumers_borrow_large_recipe_headers_on_readers_and_writers() {
        let (_directory, store, root, header) =
            crate::derived::tests::support::pending_header_catalogue(1_000);
        assert!(
            precision_project_format::encode_record(&header)
                .unwrap()
                .len()
                > 16 * 1024
        );
        let envelope = Envelope::new().unwrap();
        let expected = envelope.figure(&header, 1).unwrap();
        drop(header);
        let reader = store.read().unwrap();
        assert_usage(&reader, &root, &envelope, expected, false);
        drop(reader);
        let writer = store.write().unwrap();
        assert_usage(&writer, &root, &envelope, expected, true);
    }

    fn assert_usage(
        reader: &impl StoreRead,
        root: &crate::derived::storage::CatalogRoot,
        envelope: &Envelope,
        expected: crate::derived::usage::envelope::HeaderFigure,
        writing: bool,
    ) {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(16 * 1024)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let allocations = allocation_counter::measure(|| {
            let mut visited = 0;
            let directory = FamilyDirectory::read(reader).unwrap();
            let routed = visit_header_lifecycles(
                reader,
                &directory,
                &memory,
                &|| Ok(()),
                |namespace, _, projected| {
                    let header = HeaderLifecycle::verified(namespace, projected)?.unwrap();
                    let figure =
                        envelope.figure_from_slots(header.slot, header.unavailable_producer, 1)?;
                    assert_eq!(figure.slot, expected.slot);
                    assert_eq!(figure.effective(), expected.effective());
                    visited += 1;
                    Ok(ControlFlow::Continue(()))
                },
            )
            .unwrap()
            .continue_value()
            .expect("lifecycle traversal must complete");
            assert_eq!(routed, 1);
            assert_eq!(visited, 1);
            let std::ops::ControlFlow::Continue(usage) =
                crate::derived::usage::measure(reader, &bounds).unwrap()
            else {
                panic!("catalogue usage stopped");
            };
            let physical =
                crate::derived::usage::physical_measures(reader, &memory, &|| Ok(()), None, &[])
                    .unwrap()
                    .continue_value()
                    .expect("physical measurement must complete");
            assert_eq!(usage.namespaces, 1);
            assert_eq!(usage.historical_headers, 0);
            assert_eq!(usage.invalid_headers, 0);
            assert_eq!(
                usage.lifecycle_bytes,
                expected.slot + crate::derived::usage::root_variable_bytes(root).unwrap()
            );
            assert_eq!(
                usage.reserved_lifecycle_bytes,
                expected.effective() + envelope.root()
            );
            assert_eq!(usage.out_of_envelope_bytes, expected.excess());
            assert_eq!(physical.namespaces, 1);
            assert_eq!(physical.bytes, usage.actual_bytes());
            assert_eq!(physical.lifecycle, usage.lifecycle_bytes);
            assert_eq!(physical.reserve, usage.reserved_lifecycle_bytes);
        });
        assert!(
            allocations.bytes_max <= bounds.limit(ResourceBound::PassMemory),
            "{allocations:?}"
        );
        eprintln!(
            "writer={writing} usage_allocation_peak_bytes={} lifecycle_projection_bytes={LIFECYCLE_PROJECTION_BYTES}",
            allocations.bytes_max
        );
    }
}
