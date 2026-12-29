use std::fmt;
use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::{
    MemoryReservation, ResourceAdmission, RunAttestation, ScopedMemory,
};
use precision_store::{SnapshotValues, StoreError, StoreRead, TableName};
use precision_wire_model::{SourceModel, WireValue};

use super::super::{emission::hash_value_checked, namespace_measures::AttestationOwnerMeasure};
use super::binding_integer::BindingInteger;
use super::control::NamespaceControl;
use super::error::MetadataSourceReadError;
use super::identity::EditionIdentity;
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::metadata_binding::MetadataBinding;
use super::metadata_part::MetadataPart;
use super::production::NamespaceProduction;
use super::resolve::{
    MetadataRole, read_current_metadata_role, read_production_facts, read_projected_production,
};
use crate::derived::FamilyTables;
use crate::derived::storage::stored_row::{
    row_failure, with_row_checked, with_verified_row_replay,
};
use crate::{DerivedError, JournalError, NamespaceSource};

enum RowVisit<Value, Failure> {
    Unvisited,
    Repeated,
    Projected(ControlFlow<(), Result<Value, Failure>>),
    Refused(JournalError),
}

/// Canonical metadata borrowed from one validated role in a committed snapshot.
///
/// Consumers admit their retained projections before constructing them.
#[derive(bon::Builder)]
#[builder(start_fn(vis = "pub(super)"), builder_type(vis = "pub(super)"))]
pub struct NamespaceMetadataSource<'snapshot, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    reader: &'snapshot dyn StoreRead,
    tables: &'snapshot FamilyTables,
    memory: &'memory ScopedMemory<'resources, A>,
    namespace: &'snapshot NamespaceId,
    source: NamespaceSource,
    edition: Option<EditionIdentity>,
    has_attestation: bool,
}

impl<A: ResourceAdmission + ?Sized> fmt::Debug for NamespaceMetadataSource<'_, '_, '_, A> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("NamespaceMetadataSource")
            .field("namespace", &self.namespace)
            .field("source", &self.source)
            .field("available", &self.available())
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> NamespaceMetadataSource<'_, '_, '_, A> {
    /// Logical namespace whose metadata is inspected.
    #[must_use]
    pub const fn namespace(&self) -> NamespaceId {
        *self.namespace
    }

    /// Independently retained production role selected by the caller.
    #[must_use]
    pub const fn source(&self) -> NamespaceSource {
        self.source
    }

    /// Whether this role has a validated retained source.
    #[must_use]
    pub const fn available(&self) -> bool {
        self.edition.is_some()
    }
}

impl<A> NamespaceMetadataSource<'_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Complete metadata identity, independent of the payload-only continuation.
    ///
    /// # Errors
    /// Original source, canonical emission, admission or checkpoint refusal.
    pub(crate) fn binding(
        &self,
        bounds: &precision_resource_bounds::ResourceBounds,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), precision_binary_model::InputIdentity>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let _frame = self
            .memory
            .reserve(
                (size_of::<MetadataBinding>()
                    + size_of::<Option<precision_binary_model::InputIdentity>>())
                    as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let mut control = None;
        let mut retention_limit = None;
        let control_visit = self.visit_control(checkpoint, |context, value| {
            let ControlFlow::Continue(digest) =
                hash_value_checked(value, self.memory, &mut || checkpoint())?
            else {
                return Ok(ControlFlow::Break(()));
            };
            control = Some(digest);
            self.read_retention_limit(context, value, checkpoint, &mut retention_limit)
        })?;
        let ControlFlow::Continue(control_visit) = control_visit else {
            return Ok(ControlFlow::Break(()));
        };
        control_visit?;
        let control = control.ok_or(DerivedError::Projection(
            precision_wire_model::ProjectionError::ZeroRoot,
        ))?;
        let ControlFlow::Continue(production) = read_production_facts(
            self.reader,
            self.tables,
            self.namespace(),
            self.source,
            self.memory,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let binding = MetadataBinding::builder()
            .namespace(self.namespace())
            .source(self.source)
            .family(precision_binary_model::InputIdentity::of_content(
                &self.tables.generation().get().to_be_bytes(),
            ))
            .control(control)
            .maybe_production(self.edition.map(EditionIdentity::identity))
            .maybe_bytes_verified(production.map(|production| {
                production.measures.measures().memory
                    <= bounds.limit(precision_resource_bounds::ResourceBound::PassMemory)
            }))
            .maybe_retention_limit_value(
                retention_limit.map(|limit| BindingInteger::new(bounds.limit(limit.bound()))),
            )
            .build();
        hash_value_checked(&binding, self.memory, &mut || checkpoint())
    }

    fn read_retention_limit(
        &self,
        context: &precision_wire_model::SourceContext<'_>,
        value: &dyn WireValue,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        retention_limit: &mut Option<crate::RetentionLimit>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let mut visit = |node: precision_wire_model::WireNode<'_>| {
            checkpoint()?;
            visit_path(
                node,
                &["state", "cause", "limit"],
                context,
                (self.memory, checkpoint),
                &mut |limit| {
                    let precision_wire_model::WireNode::Text(text) = limit else {
                        return Ok(ControlFlow::Continue(()));
                    };
                    for (name, limit) in [
                        ("entry_count", crate::RetentionLimit::EntryCount),
                        ("pass_memory", crate::RetentionLimit::PassMemory),
                    ] {
                        let ControlFlow::Continue(named) = text
                            .try_equals_in(name, context)
                            .map_err(crate::DerivedError::from)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        if named {
                            *retention_limit = Some(limit);
                            break;
                        }
                    }
                    Ok(ControlFlow::Continue(()))
                },
            )
        };
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let frame = self
            .memory
            .checked_bytes(
                size_of_val(&visit) as u64,
                size_of::<
                    Result<
                        precision_wire_model::Projection,
                        precision_wire_model::ProjectionVisitError<JournalError>,
                    >,
                >() as u64,
            )
            .and_then(|bytes| {
                self.memory.checked_bytes(
                    bytes,
                    size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
                )
            })
            .map_err(Into::<DerivedError>::into)?;
        let _frame = self
            .memory
            .reserve(frame)
            .map_err(Into::<DerivedError>::into)?;
        let projection = precision_wire_model::try_project(value, &mut visit);
        drop(visit);
        checked_projection(projection)
    }

    /// Actual confirmed digest from this snapshot, absent when no accepted baseline exists.
    /// A nested source stop remains a neutral break.
    ///
    /// # Errors
    /// Original role, source, admission or checkpoint refusal.
    pub fn confirmed_content_digest(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<precision_binary_model::InputIdentity>>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoint()?;
        let ControlFlow::Continue(confirmed) = read_production_facts(
            self.reader,
            self.tables,
            self.namespace(),
            NamespaceSource::Confirmed,
            self.memory,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        checkpoint()?;
        Ok(ControlFlow::Continue(
            confirmed
                .as_ref()
                .map(|source| source.measures.content_digest()),
        ))
    }

    /// Logical retention figures measured from the observed production.
    /// A nested source stop remains a neutral break.
    ///
    /// # Errors
    /// Original source, admission or checkpoint refusal.
    pub fn retention_hold(
        &self,
        limit: crate::RetentionLimit,
        bounds: &precision_resource_bounds::ResourceBounds,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), crate::RetentionHold>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = self
            .memory
            .reserve(
                (size_of::<crate::RetentionHold>()
                    + size_of::<crate::derived::retention_measure::RetentionMeasure>())
                    as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        checkpoint()?;
        let ControlFlow::Continue(observed) = read_production_facts(
            self.reader,
            self.tables,
            self.namespace(),
            NamespaceSource::Observed,
            self.memory,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let observed = observed.ok_or_else(|| {
            row_failure(super::error::SourceResolutionError::MissingObserved {
                namespace: self.namespace(),
            })
        })?;
        let measures = observed.measures.measures();
        let measure = crate::derived::retention_measure::RetentionMeasure::of_parts(
            measures.counts.claims,
            measures.counts.reads,
            measures.memory,
        );
        let hold = crate::derived::retention_measure::hold_for_measure(measure, limit, bounds);
        checkpoint()?;
        Ok(ControlFlow::Continue(hold))
    }

    /// Visits the actual logical control without materializing its lifecycle metadata.
    /// The callback borrows the original source context.
    /// A nested source stop remains distinct from the consumer result.
    ///
    /// # Errors
    /// Original row, source, admission or checkpoint refusal; consumer failures remain separate.
    pub fn visit_control<V>(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut consume: impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<ControlFlow<(), Result<(), V>>, JournalError> {
        let table = self.tables.namespaces()?;
        let key = self.namespace.identity_ref().digest();
        if !self.reader.has_stable_read_view() {
            return self.visit_row::<NamespaceControl, V>(
                table,
                key,
                MetadataPart::Control,
                checkpoint,
                consume,
            );
        }
        self.visit_exact_row(
            table,
            key,
            MetadataPart::Control,
            checkpoint,
            move |bytes, memory, checkpoint| match super::control::verified_metadata::visit_drift(
                bytes,
                memory,
                checkpoint,
                &mut consume,
            )? {
                ControlFlow::Continue(Some(visited)) => Ok(ControlFlow::Continue(visited)),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                ControlFlow::Continue(None) => with_row_checked::<NamespaceControl, A, V>(
                    bytes,
                    memory,
                    checkpoint,
                    &mut consume,
                ),
            },
        )
    }

    /// Visits exact producing fields, or no value when the confirmed source is unavailable.
    /// The callback borrows the original source context.
    /// A nested source stop remains distinct from the consumer result.
    ///
    /// # Errors
    /// Original row, source, admission or checkpoint refusal; consumer failures remain separate.
    pub fn visit_production<V>(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut consume: impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<ControlFlow<(), Option<Result<(), V>>>, JournalError> {
        let Some(edition) = self.edition.as_ref() else {
            return Ok(ControlFlow::Continue(None));
        };
        let table = self.tables.namespaces()?;
        if self.reader.has_stable_read_view() {
            // The selected role proved the complete canonical producing row
            // and its immutable edition on this view before metadata delivery.
            let replay =
                move |bytes: &[u8],
                      memory: &ScopedMemory<'_, A>,
                      checkpoint: &dyn Fn() -> Result<(), JournalError>| {
                    with_verified_row_replay::<NamespaceProduction, A, V>(
                        bytes,
                        memory,
                        checkpoint,
                        &mut consume,
                    )
                };
            let result = match self.reader.exact_value_reads() {
                Some(values) => {
                    self.visit_supplied_production(values, table, edition, checkpoint, replay)
                }
                None => self.visit_exact_row(
                    table,
                    &EditionLocation::key_for(self.namespace, edition),
                    MetadataPart::Production,
                    checkpoint,
                    replay,
                ),
            };
            return result.map(|flow| flow.map_continue(Some));
        }
        let key = EditionLocation::key_for(self.namespace, edition);
        self.visit_row::<NamespaceProduction, V>(
            table,
            &key,
            MetadataPart::Production,
            checkpoint,
            consume,
        )
        .map(|flow| flow.map_continue(Some))
    }

    /// Visits the complete producing attestation, absent before an accepted execution exists.
    /// The callback borrows the original source context.
    /// A nested source stop remains distinct from the consumer result.
    ///
    /// # Errors
    /// Original row, source, admission or checkpoint refusal; consumer failures remain separate.
    pub fn visit_attestation<V>(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<ControlFlow<(), Option<Result<(), V>>>, JournalError> {
        let Some(edition) = self.edition.as_ref().filter(|_| self.has_attestation) else {
            return Ok(ControlFlow::Continue(None));
        };
        self.visit_row::<RunAttestation, V>(
            self.tables.attestations()?,
            &EditionLocation::key_for(self.namespace, edition),
            MetadataPart::Attestation,
            checkpoint,
            consume,
        )
        .map(|flow| flow.map_continue(Some))
    }

    fn visit_row<Root: SourceModel, V>(
        &self,
        table: TableName<'_>,
        expected_key: &[u8],
        part: MetadataPart,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut consume: impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<ControlFlow<(), Result<(), V>>, JournalError>
    where
        Root::Error: std::error::Error + Send + Sync + 'static,
    {
        self.visit_exact_row(
            table,
            expected_key,
            part,
            checkpoint,
            move |bytes, memory, checkpoint| {
                with_row_checked::<Root, A, V>(bytes, memory, checkpoint, |context, value| {
                    consume(context, value)
                })
            },
        )
    }

    /// Measures both canonical lifecycle values already proved in this stable view.
    pub(crate) fn verified_lifecycle_lengths(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), (u64, u64)>, JournalError> {
        if !self.reader.has_stable_read_view() {
            return Err(DerivedError::UnreportedSourceInspection.into());
        }
        let values = (size_of::<u64>()
            + size_of::<TableName<'_>>()
            + size_of::<Result<ControlFlow<(), u64>, JournalError>>()) as u64;
        let frame = self.memory.reserve(values);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(Into::<DerivedError>::into)?;
        let table = self.tables.namespaces()?;
        let ControlFlow::Continue(state) = self.verified_length(
            table,
            self.namespace.identity_ref().digest(),
            MetadataPart::Control,
            &["state"],
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let edition = self
            .edition
            .as_ref()
            .ok_or(DerivedError::RouteWithoutHeader {
                namespace: *self.namespace,
            })?;
        let producer = |bytes: &[u8],
                        memory: &ScopedMemory<'_, A>,
                        checkpoint: &dyn Fn() -> Result<(), JournalError>| {
            Self::measure_verified_field(
                bytes,
                memory,
                &["recipe", "identity", "producer"],
                checkpoint,
            )
        };
        let length = match self.reader.exact_value_reads() {
            Some(values) => {
                self.visit_supplied_production(values, table, edition, checkpoint, producer)?
            }
            None => self.visit_exact_row(
                table,
                &EditionLocation::key_for(self.namespace, edition),
                MetadataPart::Production,
                checkpoint,
                producer,
            )?,
        };
        Ok(length.map_continue(|length| match length {
            Ok(length) => (state, length),
            Err(impossible) => match impossible {},
        }))
    }

    fn verified_length(
        &self,
        table: TableName<'_>,
        expected_key: &[u8],
        part: MetadataPart,
        path: &[&str],
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), u64>, JournalError> {
        let length = self.visit_exact_row::<u64, std::convert::Infallible>(
            table,
            expected_key,
            part,
            checkpoint,
            |bytes, memory, checkpoint| {
                Self::measure_verified_field(bytes, memory, path, checkpoint)
            },
        )?;
        Ok(length.map_continue(|result| match result {
            Ok(bytes) => bytes,
            Err(impossible) => match impossible {},
        }))
    }

    fn measure_verified_field(
        bytes: &[u8],
        memory: &ScopedMemory<'_, A>,
        path: &[&str],
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Result<u64, std::convert::Infallible>>, JournalError> {
        use crate::derived::storage::stored_row::checked_replay_source_failure;
        use precision_project_format::SourceDocument;

        let admitted =
            memory.reserve(size_of::<SourceDocument<'_, '_, '_, A, JournalError>>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _admitted = admitted.map_err(Into::<DerivedError>::into)?;
        let document = SourceDocument::parse_checked(bytes, memory, checkpoint)
            .map_err(checked_replay_source_failure::<A>)?;
        let ControlFlow::Continue(document) = document else {
            return Ok(ControlFlow::Break(()));
        };
        match document
            .object_member_span(path)
            .map_err(checked_replay_source_failure::<A>)?
        {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(Some(span)) => Ok(ControlFlow::Continue(Ok(span.len() as u64))),
            ControlFlow::Continue(None) => Err(DerivedError::UnreportedSourceInspection.into()),
        }
    }

    fn visit_exact_row<T, V>(
        &self,
        table: TableName<'_>,
        expected_key: &[u8],
        part: MetadataPart,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut consume: impl FnMut(
            &[u8],
            &ScopedMemory<'_, A>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), Result<T, V>>, JournalError>,
    ) -> Result<ControlFlow<(), Result<T, V>>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let result = size_of::<RowVisit<T, V>>();
        let visiting = result.max(size_of::<Result<ControlFlow<(), Result<T, V>>, JournalError>>());
        let backend = result
            + size_of::<Result<precision_store::VisitOutcome, precision_store::StoreError>>();
        let diagnostic = result + size_of::<MetadataSourceReadError>();
        let bytes = expected_key.len()
            + size_of::<TableName<'_>>()
            + size_of_val(&consume)
            + size_of_val(checkpoint)
            + visiting.max(backend).max(diagnostic);
        let frame = self.memory.reserve(bytes as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(Into::<DerivedError>::into)?;
        checkpoint()?;
        let mut outcome = RowVisit::Unvisited;
        let stored = self.reader.visit(table, expected_key, &mut |key, bytes| {
            if !matches!(outcome, RowVisit::Unvisited) {
                if matches!(outcome, RowVisit::Projected(ControlFlow::Continue(Ok(_)))) {
                    outcome = RowVisit::Repeated;
                }
                return ControlFlow::Break(());
            }
            if key != expected_key {
                outcome = RowVisit::Refused(
                    row_failure(MetadataSourceReadError::Key {
                        namespace: self.namespace(),
                        part,
                    })
                    .into(),
                );
                return ControlFlow::Break(());
            }
            outcome = match consume(bytes, self.memory, checkpoint) {
                Ok(result) => RowVisit::Projected(result),
                Err(cause) => RowVisit::Refused(cause),
            };
            ControlFlow::Break(())
        });
        self.finish_row(part, checkpoint, stored, outcome)
    }

    fn visit_supplied_production<T, V>(
        &self,
        values: &dyn SnapshotValues,
        table: TableName<'_>,
        edition: &EditionIdentity,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnMut(
            &[u8],
            &ScopedMemory<'_, A>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), Result<T, V>>, JournalError>,
    ) -> Result<ControlFlow<(), Result<T, V>>, JournalError> {
        type KeyInputs<'a> = Option<(&'a NamespaceId, &'a EditionIdentity)>;
        type Reply<T, V> = Result<ControlFlow<(), Result<T, V>>, JournalError>;
        const RETIRED_KEY_BYTES: usize = EDITION_KEY_BYTES + size_of::<KeyInputs<'_>>();

        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut pending: KeyInputs<'_> = Some((self.namespace, edition));
        let mut supply = |lookup: &mut dyn FnMut(&[u8])| {
            if let Some((namespace, edition)) = pending.take() {
                lookup(&EditionLocation::key_for(namespace, edition));
            }
        };
        let result = size_of::<RowVisit<T, V>>();
        let common = size_of_val(&supply)
            + size_of::<TableName<'_>>()
            + size_of_val(&consume)
            + size_of_val(checkpoint)
            + size_of::<MemoryReservation<'_, '_, A>>();
        // The receiver owns the admission and uses its original workspace.
        let receiver = size_of::<(u64, &dyn Fn() -> Result<(), JournalError>, &mut ())>();
        let lookup = receiver
            + RETIRED_KEY_BYTES
            + size_of::<&dyn SnapshotValues>()
            + size_of::<Result<(), StoreError>>()
            + result;
        let delivery = receiver + result.max(size_of::<Reply<T, V>>());
        let finish =
            result + size_of::<Result<(), StoreError>>().max(size_of::<MetadataSourceReadError>());
        let retained = (common + delivery.max(finish)) as u64;
        let admitted = (common + lookup.max(delivery).max(finish)) as u64;
        let frame = self.memory.reserve(admitted);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(Into::<DerivedError>::into)?;
        checkpoint()?;
        let mut receiver = (
            frame,
            RowVisit::Unvisited,
            consume,
            checkpoint,
            admitted - retained,
        );
        let stored = values.visit_value_with_key(table, &mut supply, &mut |bytes| {
            let (frame, outcome, consume, checkpoint, retired) = &mut receiver;
            match outcome {
                RowVisit::Unvisited => {
                    let released = frame.shrink(*retired);
                    debug_assert!(released);
                    *outcome = match consume(bytes, frame.workspace(), *checkpoint) {
                        Ok(result) => RowVisit::Projected(result),
                        Err(cause) => RowVisit::Refused(cause),
                    };
                }
                RowVisit::Projected(ControlFlow::Continue(Ok(_))) => {
                    *outcome = RowVisit::Repeated;
                }
                _ => {}
            }
        });
        let (_frame, outcome, consume, _, _) = receiver;
        drop(consume);
        self.finish_row(MetadataPart::Production, checkpoint, stored, outcome)
    }

    fn finish_row<T, V, S>(
        &self,
        part: MetadataPart,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        stored: Result<S, StoreError>,
        outcome: RowVisit<T, V>,
    ) -> Result<ControlFlow<(), Result<T, V>>, JournalError> {
        match outcome {
            RowVisit::Refused(cause) => Err(cause),
            RowVisit::Repeated => Err(row_failure(MetadataSourceReadError::Repeated {
                namespace: self.namespace(),
                part,
            })
            .into()),
            RowVisit::Projected(ControlFlow::Continue(Ok(value))) => {
                stored?;
                checkpoint()?;
                Ok(ControlFlow::Continue(Ok(value)))
            }
            RowVisit::Projected(outcome) => Ok(outcome),
            RowVisit::Unvisited => {
                stored?;
                Err(row_failure(MetadataSourceReadError::Missing {
                    namespace: self.namespace(),
                    part,
                })
                .into())
            }
        }
    }
}

fn checked_projection(
    result: Result<
        precision_wire_model::Projection,
        precision_wire_model::ProjectionVisitError<JournalError>,
    >,
) -> Result<ControlFlow<()>, JournalError> {
    match result {
        Ok(precision_wire_model::Projection::Completed) => Ok(ControlFlow::Continue(())),
        Ok(precision_wire_model::Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(precision_wire_model::ProjectionVisitError::Visitor { source }) => Err(source),
        Err(precision_wire_model::ProjectionVisitError::Projection { source }) => {
            Err(DerivedError::from(source).into())
        }
    }
}

/// Visits the value `path` leads to through nested objects, when the node holds one.
fn visit_path<A>(
    node: precision_wire_model::WireNode<'_>,
    path: &[&str],
    context: &precision_wire_model::SourceContext<'_>,
    (memory, checkpoint): (&ScopedMemory<'_, A>, &dyn Fn() -> Result<(), JournalError>),
    visit: &mut dyn FnMut(
        precision_wire_model::WireNode<'_>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let Some((name, following)) = path.split_first() else {
        return visit(node);
    };
    let precision_wire_model::WireNode::Object(object) = node else {
        return Ok(ControlFlow::Continue(()));
    };
    checked_members(object, memory, checkpoint, &mut |member, value| {
        checkpoint()?;
        let ControlFlow::Continue(selected) = member
            .try_equals_in(name, context)
            .map_err(crate::DerivedError::from)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if selected {
            return visit_path(value, following, context, (memory, checkpoint), visit);
        }
        Ok(ControlFlow::Continue(()))
    })
}

fn checked_members<A>(
    object: &dyn precision_wire_model::WireObject,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    visit: &mut impl FnMut(
        precision_wire_model::WireText<'_>,
        precision_wire_model::WireNode<'_>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    checked?;
    let frame = memory
        .checked_bytes(
            size_of_val(visit) as u64,
            size_of::<
                Result<
                    precision_wire_model::Projection,
                    precision_wire_model::ProjectionVisitError<JournalError>,
                >,
            >() as u64,
        )
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
            )
        })
        .map_err(Into::<DerivedError>::into)?;
    let _frame = memory.reserve(frame).map_err(Into::<DerivedError>::into)?;
    checked_projection(precision_wire_model::try_visit_members(object, visit))
}

/// Resolves one role and keeps its fixed integrity grants alive through actual consumption.
pub(crate) fn with_metadata_source<A, O, V>(
    reader: &dyn StoreRead,
    tables: &FamilyTables,
    namespace: &NamespaceId,
    source: NamespaceSource,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    consume: impl FnOnce(
        &NamespaceMetadataSource<'_, '_, '_, A>,
        &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), O>, V>,
) -> Result<ControlFlow<(), Result<O, V>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    with_metadata_source_in::<false, _, _, _>(
        reader,
        tables,
        namespace,
        source,
        memory,
        checkpoint,
        (consume, 0, None),
    )
}

/// Resolves metadata while the caller still owns its vacant result on the same account.
pub(crate) fn with_metadata_source_in<const LIFECYCLE_REPLY: bool, A, O, V>(
    reader: &dyn StoreRead,
    tables: &FamilyTables,
    namespace: &NamespaceId,
    source: NamespaceSource,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    (consume, admitted_callbacks, lifecycle_reply): (
        impl FnOnce(
            &NamespaceMetadataSource<'_, '_, '_, A>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), O>, V>,
        usize,
        Option<&MemoryReservation<'_, '_, A>>,
    ),
) -> Result<ControlFlow<(), Result<O, V>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    checkpoint()?;
    let (resolving, consuming, role_tag) = metadata_phase_bytes::<LIFECYCLE_REPLY, A, O, V>();
    // The callbacks move into the lifecycle consumer. Their original
    // capture storage stays admitted while producing facts are resolved.
    let callbacks = if LIFECYCLE_REPLY {
        admitted_callbacks
    } else {
        0
    };
    let consumer = size_of_val(&consume).saturating_sub(callbacks);
    let frame = memory.reserve((size_of::<&NamespaceId>() + consumer + resolving) as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(Into::<DerivedError>::into)?;
    let current = if let Some(reply) = lifecycle_reply.filter(|reply| {
        LIFECYCLE_REPLY
            && std::ptr::eq(memory, reply.workspace())
            && reader.has_stable_read_view()
            && memory.admission().live_memory_admission_is_passive()
    }) {
        let vacant = size_of::<Result<ControlFlow<(), Result<O, V>>, JournalError>>();
        let ControlFlow::Continue(current) = NamespaceControl::current_production_key_in(
            reader,
            tables,
            namespace.identity_ref().digest(),
            reply,
            vacant,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        current
    } else {
        None
    };
    let resolved = if let Some(current) = current {
        let ControlFlow::Continue(role) =
            read_current_metadata_role(reader, tables, namespace, source, &current, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Some(role)
    } else {
        let ControlFlow::Continue(envelope) =
            read_projected_production::<A, AttestationOwnerMeasure>(
                reader, tables, namespace, source, memory, None,
            )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(envelope) = envelope {
            if envelope.validate_attestation(reader, tables)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Some(envelope.into_metadata_role())
        } else {
            None
        }
    };
    checkpoint()?;
    if consuming > resolving {
        let admitted = frame.grow((consuming - resolving) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(Into::<DerivedError>::into)?;
    } else {
        let retired = frame.shrink((resolving - consuming) as u64);
        debug_assert!(retired);
    }
    let metadata = NamespaceMetadataSource::builder()
        .reader(reader)
        .tables(tables)
        .memory(memory)
        .namespace(namespace)
        .source(source)
        .maybe_edition(resolved.as_ref().map(|value| value.edition))
        .has_attestation(resolved.as_ref().is_some_and(|value| value.has_attestation))
        .build();
    // The view carries its validated locator through delivery.
    drop(resolved);
    let retired = frame.shrink(role_tag.min(consuming) as u64);
    debug_assert!(retired);
    let result = consume(&metadata, checkpoint);
    if matches!(result, Ok(ControlFlow::Continue(_))) {
        checkpoint()?;
    }
    Ok(match result {
        Ok(ControlFlow::Continue(value)) => ControlFlow::Continue(Ok(value)),
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(cause) => ControlFlow::Continue(Err(cause)),
    })
}

fn metadata_phase_bytes<
    const LIFECYCLE_REPLY: bool,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    O,
    V,
>() -> (usize, usize, usize) {
    let setup = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    // Keep ownership of the guard independently of the checkpoint's reply.
    // The parent has yet to initialize its result throughout this operation.
    let credit = if LIFECYCLE_REPLY {
        size_of::<Result<ControlFlow<()>, JournalError>>()
            .saturating_sub(size_of::<MemoryReservation<'_, '_, A>>())
    } else {
        0
    };
    let resolving = setup
        .max(size_of::<Result<(), JournalError>>())
        .saturating_sub(credit);
    let role_tag =
        size_of::<Option<MetadataRole<'_, '_, A>>>() - size_of::<MetadataRole<'_, '_, A>>();
    let consuming = (role_tag
        + size_of::<Result<ControlFlow<(), O>, V>>()
        + size_of::<NamespaceMetadataSource<'_, '_, '_, A>>()
            .max(size_of::<Result<(), JournalError>>()))
    .saturating_sub(credit);
    (resolving, consuming, role_tag)
}

#[cfg(test)]
mod tests;
