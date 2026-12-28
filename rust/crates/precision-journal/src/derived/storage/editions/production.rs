use std::ops::{ControlFlow, Range};

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::{
    CanonicalStoredMembers, CanonicalStoredRoot, CanonicalStoredTerminal, EmissionError,
    EmissionMode, EmissionSink, ModelSourceError, ObservedRecordField, ObservedRecordLayout,
    StoredFirstText, StoredInspectionFields, StoredLastMemberValidation, StoredMemberValidation,
    StoredObjectModel, StoredObjectObservationLoan, StoredScalar, StoredTerminalLocations,
    StoredTerminalMemberValidation, inspect_stored_object_with_admitted_observation_in,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{CollectionSourceError, ObjectModelError, Projection, WireNode};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::super::cursor::namespace_from_digest;
use super::super::emission::{hash_canonical_row, hash_stored_bytes, stored_hash_checkpoint};
use super::super::keys::NAMESPACE_KEY_LEN;
use super::super::kind_counts::KindCounts;
#[cfg(test)]
use super::super::namespace_measures::ReservedNamespaceMeasures;
use super::super::namespace_measures::{
    AttestationOwnerMeasure, InspectedProductionRow, NamespaceMeasures, NamespaceMetadataMeasures,
    ProductionField, ProductionFields, ProductionMeasure, ProductionMeasureOutput,
    TerminalSelectionLoan, retained_production_reply,
};
use super::super::stored_row::{StoredReadRefusal, open_row_via, row_failure};
use super::identity::EditionIdentity;
use crate::AnalysisRevision;
use crate::derived::recipe::{
    ResourceMembers, StoredRecipeFacts, namespace_from_observed_record, namespace_from_record,
    verify_bound_recipe,
};
use crate::derived::{DerivedError, DerivedRecipe, NamespaceEvidenceMemo};

/// Immutable producing metadata bound to exact item bytes and both namespace indexes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = NamespaceProductionView)]
#[wire_source(error = NamespaceProductionSourceError)]
pub(crate) struct NamespaceProduction<Recipe = DerivedRecipe> {
    /// Semantic namespace owning every source row and index entry.
    pub(crate) namespace: NamespaceId,
    /// Actual realisation and reconstruction metadata.
    pub(crate) recipe: Recipe,
    /// Original accepted execution view, absent before a complete result exists.
    pub(crate) read_revision: Option<AnalysisRevision>,
    /// Qualification mapping, present exactly when the production is qualified.
    pub(crate) mapping: Option<InputIdentity>,
    /// Accepted evidence binding, present exactly when the production is qualified.
    pub(crate) evidence: Option<NamespaceEvidenceMemo>,
    /// Original item and index key/value bytes.
    pub(crate) bytes: u64,
    /// Original stored item value bytes.
    pub(crate) memory: u64,
    /// Complete item counts by kind.
    pub(crate) counts: KindCounts,
    /// Original framed item-row digest.
    pub(crate) content_digest: InputIdentity,
    /// Complete producing-attestation identity, absent before an accepted execution exists.
    pub(crate) producing_attestation: Option<InputIdentity>,
}

#[expect(
    clippy::indexing_slicing,
    reason = "a const evaluation stops the build when the field is absent"
)]
const fn production_field_slot(fields: &[ProductionField; 10], field: ProductionField) -> usize {
    let mut index = 0;
    while fields[index] as usize != field as usize {
        index += 1;
    }
    index
}

/// Coordinates of a production record lent by the caller's pending reply.
type ProductionObservation<'loan, 'memory, 'resources, A> = StoredObjectObservationLoan<
    'loan,
    'memory,
    'resources,
    A,
    { ProductionField::NAMES.len() },
    NamespaceProduction,
>;

/// Measures of a production with the binding its record proved.
#[cfg(test)]
type BoundMeasures<'memory, 'resources, A, M> = (
    ReservedNamespaceMeasures<'memory, 'resources, A, M>,
    ProductionBinding,
);

/// Inspected production row whose binding is prepared and not yet verified.
type InspectedBinding<'source, 'key, 'memory, 'resources, A, MeasureOutput, Key> =
    InspectedProductionRow<
        'source,
        'memory,
        'resources,
        NamespaceProduction,
        A,
        MeasureOutput,
        PreparedProductionBinding<'source, 'memory, 'resources, A>,
        &'key Key,
    >;

/// Binding of a production with its canonical bytes and their account.
type BoundSource<'source, 'memory, 'resources, A> = (
    ProductionBinding,
    &'source [u8],
    &'memory ScopedMemory<'resources, A>,
);

macro_rules! production_record_members {
    ($($index:literal: $name:ident => $project:ident $(::<$model:ty $(, $fields:literal)?>)? => $error:ident),+ $(,)?) => {
        impl StoredInspectionFields for AttestationOwnerMeasure {
            const COMPACT_REPLAY_NAMES: &'static [&'static str] = &ProductionField::NAMES;
            const USES_ONLY_ROOT_TAIL: bool = {
                const FIELDS: [ProductionField; 10] = [$(ProductionField::$name),+];
                let tail = FIELDS.len() - 4;
                production_field_slot(&FIELDS, ProductionField::Namespace) >= tail
                    && production_field_slot(&FIELDS, ProductionField::ProducingAttestation) >= tail
                    && production_field_slot(&FIELDS, ProductionField::ReadRevision) >= tail
                    && production_field_slot(&FIELDS, ProductionField::Recipe) >= tail
            };
            const COMPACT_REPLAY_MEMBERS: &'static [usize] = &{
                const FIELDS: [ProductionField; 10] = [$(ProductionField::$name),+];
                [
                    production_field_slot(&FIELDS, ProductionField::Namespace),
                    production_field_slot(&FIELDS, ProductionField::ProducingAttestation),
                    production_field_slot(&FIELDS, ProductionField::ReadRevision),
                    production_field_slot(&FIELDS, ProductionField::Recipe),
                ]
            };
        }

        impl StoredInspectionFields for NamespaceMetadataMeasures {
            const TAKES_TERMINAL_RECEIPT: bool = true;
            const COMPACT_REPLAY_NAMES: &'static [&'static str] = &ProductionField::NAMES;
            const COMPACT_REPLAY_MEMBERS: &'static [usize] = &{
                const FIELDS: [ProductionField; 10] = [$(ProductionField::$name),+];
                [
                    production_field_slot(&FIELDS, ProductionField::ContentDigest),
                    production_field_slot(&FIELDS, ProductionField::Namespace),
                    production_field_slot(&FIELDS, ProductionField::ProducingAttestation),
                    production_field_slot(&FIELDS, ProductionField::ReadRevision),
                    production_field_slot(&FIELDS, ProductionField::Recipe),
                ]
            };
        }

        impl StoredObjectModel<10> for NamespaceProduction {
            const MEMBERS: [&'static str; 10] = [$(ProductionField::$name.name()),+];
            const VALIDATES_TERMINAL_MEMBER: bool = true;
            const OBSERVED_PREFIX_PROVES_FIELDS: bool = true;
            const OBSERVED_DECLARED_TERMINAL_PROVES_LAYOUT: bool =
                <DerivedRecipe as StoredObjectModel<11>>::OBSERVED_TERMINAL_PROVES_LAYOUT
                    && <DerivedRecipe as StoredObjectModel<11>>::OBSERVED_SECOND_IDENTITY_BOUNDS;
            const COMPACT_DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = {
                const FIELDS: [ProductionField; 10] = [$(ProductionField::$name),+];
                Some((production_field_slot(&FIELDS, ProductionField::Recipe), &DerivedRecipe::MEMBERS))
            };
            const COMPACT_DECLARED_FIRST_LITERAL: Option<StoredFirstText> =
                Some(StoredFirstText::bounded::<precision_reproducibility::ArtifactIdentityKind>());
            const OBSERVED_RECORD_LAYOUT: Option<ObservedRecordLayout> = Some(ObservedRecordLayout {
                fields: &[
                    ObservedRecordField::Unsigned,
                    ObservedRecordField::Sha256 { nullable: false },
                    ObservedRecordField::ScalarObject { nullable: false },
                    ObservedRecordField::ScalarObject { nullable: true },
                    ObservedRecordField::Sha256 { nullable: true },
                    ObservedRecordField::Unsigned,
                    ObservedRecordField::Sha256 { nullable: false },
                    ObservedRecordField::Sha256 { nullable: true },
                    ObservedRecordField::ScalarObject { nullable: true },
                ],
                tail: <DerivedRecipe as StoredObjectModel<11>>::OBSERVED_LITERALS,
            });
            const COMPACT_SCALAR_MEMBERS: &'static [(usize, &'static [&'static str], &'static [StoredScalar])] = {
                const FIELDS: [ProductionField; 10] = [$(ProductionField::$name),+];
                const COUNT_SCALARS: &[StoredScalar; 6] = KindCounts::FIXED_SCALARS.unwrap();
                const EVIDENCE_SCALARS: &[StoredScalar; 2] = NamespaceEvidenceMemo::FIXED_SCALARS.unwrap();
                const REVISION_SCALARS: &[StoredScalar; 4] = AnalysisRevision::FIXED_SCALARS.unwrap();
                &[
                    (production_field_slot(&FIELDS, ProductionField::Counts), &KindCounts::MEMBERS, COUNT_SCALARS),
                    (production_field_slot(&FIELDS, ProductionField::Evidence), &NamespaceEvidenceMemo::MEMBERS, EVIDENCE_SCALARS),
                    (production_field_slot(&FIELDS, ProductionField::ReadRevision), &AnalysisRevision::MEMBERS, REVISION_SCALARS),
                ]
            };

            fn project_member<A: ResourceAdmission + ?Sized>(
                members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10>,
                index: usize,
                mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                if matches!(index, 1 | 4 | 6 | 7) {
                    let literal_emission = emission.as_mut().map(|(mode, sink)| {
                        let sink: &mut dyn EmissionSink = &mut **sink;
                        (*mode, sink)
                    });
                    if let Some(projected) = members.project_sha256_literal(index, matches!(index, 4 | 7), literal_emission)? {
                        return Ok(Some(projected));
                    }
                }
                match index {
                    $($index => members.$project $(::<$model $(, $fields)?>)?(index, emission).map_err(|failure|
                        failure.map_domain(|source| production_member_error(index, NamespaceProductionSourceError::$error {
                            source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
                        }))
                    ),)+
                    _ => Ok(None),
                }
            }

            fn validate_member<A: ResourceAdmission + ?Sized>(
                validation: &mut StoredMemberValidation<'_, '_, '_, '_, '_, A, Self::Error, 10>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                let index = validation.index();
                if Self::MEMBERS.get(index).copied() != Some(ProductionField::Recipe.name()) {
                    return Self::project_member(validation.members(), index, None);
                }
                validation.validate_object::<DerivedRecipe, 11>()
                    .map_err(|failure| failure.map_domain(|source| production_recipe_error(index, source)))
            }

            fn validate_last_member<A: ResourceAdmission + ?Sized>(
                validation: StoredLastMemberValidation<'_, '_, '_, '_, '_, A, Self::Error, 10>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                validation.validate_object::<DerivedRecipe, 11>()
                    .map_err(|failure| failure.map_domain(|source| production_recipe_error(Self::COMPACT_DECLARED_MEMBER.expect("the terminal recipe declaration exists").0, source)))
            }

            fn validate_observed_terminal_member<A: ResourceAdmission + ?Sized>(
                validation: StoredTerminalMemberValidation<'_, '_, '_, '_, A, Self::Error>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                validation.validate_object::<DerivedRecipe, 11>().map_err(|failure| {
                    let index = Self::COMPACT_DECLARED_MEMBER.expect("the terminal recipe declaration exists").0;
                    failure.map_domain(|source| production_recipe_error(index, source))
                })
            }
        }
    };
}

production_record_members! {
    0: Bytes => project_unsigned_number => Field5,
    1: ContentDigest => project_field::<InputIdentity> => Field8,
    2: Counts => project_object::<KindCounts, 6> => Field7,
    3: Evidence => project_optional_object::<NamespaceEvidenceMemo, 2> => Field4,
    4: Mapping => project_field::<Option<InputIdentity>> => Field3,
    5: Memory => project_unsigned_number => Field6,
    6: Namespace => project_field::<NamespaceId> => Field0,
    7: ProducingAttestation => project_field::<Option<InputIdentity>> => Field9,
    8: ReadRevision => project_optional_object::<AnalysisRevision, 4> => Field2,
    9: Recipe => project_object::<DerivedRecipe, 11> => Field1,
}

fn production_member_error(
    index: usize,
    source: NamespaceProductionSourceError<DerivedRecipe>,
) -> ObjectModelError<NamespaceProductionSourceError<DerivedRecipe>> {
    ObjectModelError::Members(CollectionSourceError::Element { index, source })
}

fn production_recipe_error(
    index: usize,
    source: <DerivedRecipe as precision_wire_model::SourceModel>::Error,
) -> ObjectModelError<NamespaceProductionSourceError<DerivedRecipe>> {
    production_member_error(
        index,
        NamespaceProductionSourceError::Field1 {
            source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
        },
    )
}

/// Attestation identity and recipe bounds verified by the same physical production row.
#[derive(Debug)]
pub(super) struct ProductionBinding<Recipe = Range<usize>> {
    pub(super) attestation: Option<InputIdentity>,
    pub(super) identity_bounds: ResourceMembers,
    pub(super) recipe: Recipe,
}

impl ProductionBinding {
    pub(super) fn into_attestation(self) -> ProductionBinding<()> {
        let Self {
            attestation,
            identity_bounds,
            recipe: _,
        } = self;
        ProductionBinding {
            attestation,
            identity_bounds,
            recipe: (),
        }
    }
}

pub(super) struct PreparedProductionBinding<
    'source,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    fields: StoredTerminalLocations<'source, 'memory, 'resources, A, NamespaceProduction, 10, 2>,
    accepted: bool,
    needs_membership: bool,
}

type BoundRecipe<'source, 'memory, 'resources, A> = CanonicalStoredTerminal<
    'source,
    'memory,
    'resources,
    A,
    NamespaceProduction,
    10,
    { ProductionField::ProducingAttestation as usize },
>;

impl NamespaceProduction {
    /// Reads fixed measures and verifies the binding from one validated immutable source.
    ///
    /// # Errors
    /// Original source, semantic binding, emission or cumulative admission refusal.
    #[cfg(test)]
    pub(super) fn read_bound_source<'memory, 'resources, A>(
        bytes: &[u8],
        namespace: NamespaceId,
        expected: EditionIdentity,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<
        ControlFlow<
            (),
            (
                ReservedNamespaceMeasures<'memory, 'resources, A>,
                ProductionBinding,
            ),
        >,
        DerivedError,
    >
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::read_projected_source::<A, NamespaceMeasures>(bytes, namespace, expected, memory)
    }

    /// Checks the same immutable role for the facts required by its reader.
    #[cfg(test)]
    pub(super) fn read_projected_source<'memory, 'resources, A, M>(
        bytes: &[u8],
        namespace: NamespaceId,
        expected: EditionIdentity,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), BoundMeasures<'memory, 'resources, A, M>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        M: ProductionMeasure,
    {
        Self::read_projected_result::<A, ReservedNamespaceMeasures<'memory, 'resources, A, M>>(
            bytes,
            namespace.identity_ref().digest(),
            expected.digest(),
            memory,
            (0, || None),
        )
    }

    /// Checks the complete immutable source and delivers its measured facts.
    /// An inline output uses the caller's previously admitted result slot.
    pub(super) fn read_projected_result<
        'loan,
        'memory: 'loan,
        'resources: 'memory,
        A,
        MeasureOutput,
    >(
        bytes: &[u8],
        namespace: &[u8; NAMESPACE_KEY_LEN],
        expected: &[u8; NAMESPACE_KEY_LEN],
        memory: &'memory ScopedMemory<'resources, A>,
        (spare, observe): (
            u64,
            impl FnOnce() -> Option<ProductionObservation<'loan, 'memory, 'resources, A>>,
        ),
    ) -> Result<ControlFlow<(), (MeasureOutput, ProductionBinding)>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
    {
        let opening_bytes =
            size_of::<Option<ProductionObservation<'loan, 'memory, 'resources, A>>>();
        NamespaceMeasures::read_projected_source_with::<Self, A, MeasureOutput, _, _, _, _>(
            bytes,
            memory,
            ((namespace, expected), spare, opening_bytes),
            move |bytes, root, inspect| {
                open_row_via(|| {
                    inspect_stored_object_with_admitted_observation_in::<Self, A, (), 10, _>(
                        bytes,
                        EmissionMode::Record,
                        root,
                        &ProductionField::NAMES,
                        observe(),
                        move |grant, replay, reply| {
                            inspect.project::<A, MeasureOutput::Measure, PreparedProductionBinding<'_, '_, '_, A>>(
                            grant, replay, reply, |_, _, _, _| Ok(ControlFlow::Continue(None)),
                        )
                        },
                    )
                })
            },
            |(namespace, _), fields, measures, pending_reply| {
                Self::prepare_binding(
                    fields,
                    namespace,
                    measures.read_revision_present(),
                    pending_reply,
                )
            },
            |(namespace, expected), row, prepared| {
                let ControlFlow::Continue(binding) =
                    Self::bind_prepared(row, namespace, &prepared, 0)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let ControlFlow::Continue(actual) = hash_canonical_row(row)? else {
                    return Ok(ControlFlow::Break(()));
                };
                Self::require_identity_digest(actual, expected)?;
                Ok(ControlFlow::Continue(binding))
            },
        )
    }

    /// Prepares one exact borrowed production row.
    pub(super) fn prepare_snapshot_projected_result<
        'source,
        'key,
        'loan,
        'memory: 'loan,
        'resources: 'memory,
        A,
        MeasureOutput,
        Key,
    >(
        bytes: &'source [u8],
        key: &'key Key,
        memory: &'memory ScopedMemory<'resources, A>,
        (spare, observe): (
            u64,
            impl FnOnce() -> Option<ProductionObservation<'loan, 'memory, 'resources, A>>,
        ),
    ) -> Result<
        ControlFlow<
            (),
            InspectedBinding<'source, 'key, 'memory, 'resources, A, MeasureOutput, Key>,
        >,
        DerivedError,
    >
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
        Key: super::resolve::ProductionRowKey,
    {
        let opening_bytes =
            size_of::<Option<ProductionObservation<'loan, 'memory, 'resources, A>>>();
        NamespaceMeasures::prepare_projected_source_with::<
            Self,
            A,
            MeasureOutput,
            _,
            ProductionBinding,
            _,
            _,
        >(
            bytes,
            memory,
            (key, spare, opening_bytes),
            move |bytes, root, inspect| {
                open_row_via(|| {
                    inspect_stored_object_with_admitted_observation_in::<
                        Self,
                        A,
                        MeasureOutput::Measure,
                        10,
                        _,
                    >(
                        bytes,
                        EmissionMode::Record,
                        root,
                        &ProductionField::NAMES,
                        observe(),
                        move |grant, replay, reply| {
                            inspect.project::<A, MeasureOutput::Measure, PreparedProductionBinding<'_, '_, '_, A>>(
                            grant, replay, reply, |key, fields, measures, pending| {
                                Self::prepare_proved_binding(fields, key.digests().0, measures.read_revision_present(), pending)
                            },
                        )
                        },
                    )
                })
            },
            |key, fields, measures, pending_reply| {
                let (namespace, _) = key.digests();
                Self::prepare_binding(
                    fields,
                    namespace,
                    measures.read_revision_present(),
                    pending_reply,
                )
            },
            0,
        )
    }

    /// Verifies the snapshot row while its original observation slot is empty.
    pub(super) fn finish_snapshot_projected_result<
        'source,
        'memory,
        'resources,
        A,
        MeasureOutput,
        Key,
    >(
        prepared: InspectedProductionRow<
            'source,
            'memory,
            'resources,
            Self,
            A,
            MeasureOutput,
            PreparedProductionBinding<'source, 'memory, 'resources, A>,
            &Key,
        >,
        reservation: &MemoryReservation<'memory, 'resources, A>,
        pending_reply: u64,
    ) -> Result<ControlFlow<(), (MeasureOutput, ProductionBinding)>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        MeasureOutput: ProductionMeasureOutput<'memory, 'resources, A>,
        Key: super::resolve::ProductionRowKey,
    {
        let unused = prepared.unused_original_reply(reservation, pending_reply)?;
        let bind = |key: &Key, row, prepared, unused, occupied| {
            let (namespace, _) = key.digests();
            Self::bind_original_prepared::<A, MeasureOutput::Measure>(
                row,
                namespace,
                prepared,
                (unused, occupied),
            )
        };
        let verify_identity = |key: &Key, actual| {
            let (_, edition) = key.digests();
            Self::require_identity_digest(actual, edition)
        };
        let output = size_of::<(MeasureOutput, ProductionBinding)>()
            - MeasureOutput::SEPARATELY_ADMITTED_BYTES;
        // The source reference is consumed by the provenance check before
        // hash preparation. The same guard then supplies the hash account.
        let hash_input = size_of::<(&Key, &[u8])>();
        let occupied = output + hash_input + size_of::<u8>();
        if let Some(vacant) = pending_reply.checked_sub(occupied as u64)
            && prepared.source_grant_can_change_phase(vacant)
        {
            return prepared.finish_with_identity(unused, bind, verify_identity);
        }
        prepared.finish(unused, |key, row, selected, unused| {
            let ControlFlow::Continue((binding, bytes, memory)) = bind(
                key,
                row,
                selected,
                unused,
                size_of::<(MeasureOutput::Measure, bool, bool)>() as u64,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let ControlFlow::Continue(actual) =
                hash_stored_bytes(bytes, memory, stored_hash_checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            verify_identity(key, actual)?;
            Ok(ControlFlow::Continue(binding))
        })
    }

    pub(super) fn require_identity(
        actual: InputIdentity,
        expected: EditionIdentity,
    ) -> Result<(), DerivedError> {
        Self::require_identity_digest(actual, expected.digest())
    }

    pub(super) fn require_identity_digest(
        actual: InputIdentity,
        expected: &[u8; NAMESPACE_KEY_LEN],
    ) -> Result<(), DerivedError> {
        if actual.digest() != expected {
            return Err(row_failure(ProductionBindingError::Identity {
                expected: InputIdentity::from_digest(*expected),
                actual,
            }));
        }
        Ok(())
    }

    #[cfg(test)]
    fn validate_binding(
        bytes: &[u8],
        namespace: NamespaceId,
        expected: EditionIdentity,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<ControlFlow<(), Option<InputIdentity>>, DerivedError> {
        Ok(Self::read_bound_source(bytes, namespace, expected, memory)?
            .map_continue(|(_, binding)| binding.attestation))
    }

    fn prepare_binding<'source, 'memory, 'resources, A>(
        fields: &ProductionFields<'_, 'source, 'memory, 'resources, A>,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        accepted: bool,
        (pending_reply, reply_bytes): (&MemoryReservation<'memory, 'resources, A>, usize),
    ) -> Result<
        ControlFlow<(), PreparedProductionBinding<'source, 'memory, 'resources, A>>,
        StoredReadRefusal<A::Error>,
    >
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        use ProductionField::Namespace;
        match fields
            .compare_sha256_literal_in(Namespace as usize, namespace, pending_reply, reply_bytes)
            .map_err(StoredReadRefusal::replay)?
        {
            ControlFlow::Continue(Some(Ok(()))) => {}
            ControlFlow::Continue(Some(Err(actual))) => {
                Self::require_namespace(Namespace, namespace, NamespaceId::new(actual))
                    .map_err(StoredReadRefusal::row)?;
            }
            ControlFlow::Continue(None) => {
                let ControlFlow::Continue(actual) =
                    Namespace.read::<InputIdentity, _, _>(fields, |context, value| {
                        let WireNode::Text(text) = value else {
                            return Err(StoredReadRefusal::row(
                                ProductionBindingError::NamespaceNotText,
                            ));
                        };
                        InputIdentity::parse_source_text_in(text, context)
                            .map(|parsed| parsed.map_continue(NamespaceId::new))
                            .map_err(StoredReadRefusal::Identity)
                    })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                Self::require_namespace(Namespace, namespace, actual)
                    .map_err(StoredReadRefusal::row)?;
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
        Self::remember_binding(fields, accepted)
            .map(ControlFlow::Continue)
            .ok_or(StoredReadRefusal::Unreported)
    }

    fn prepare_proved_binding<'source, 'memory, 'resources, A, Measure, Locator>(
        fields: &ProductionFields<'_, 'source, 'memory, 'resources, A>,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        accepted: bool,
        pending: TerminalSelectionLoan<
            '_,
            'memory,
            'resources,
            A,
            (
                Measure,
                PreparedProductionBinding<'source, 'memory, 'resources, A>,
                Locator,
            ),
        >,
    ) -> Result<
        ControlFlow<(), Option<PreparedProductionBinding<'source, 'memory, 'resources, A>>>,
        precision_wire_model::ProjectionError,
    >
    where
        A: ResourceAdmission + ?Sized,
    {
        let (grant, vacant) = pending.into_parts();
        let matched = fields
            .matches_verified_sha256_literal_in::<{ ProductionField::Namespace as usize }>(
                namespace, grant, vacant,
            )?;
        Ok(matched.map_continue(|matches| {
            if matches {
                Self::remember_binding(fields, accepted)
                    .filter(|binding| binding.fields.has_terminal())
            } else {
                None
            }
        }))
    }

    fn remember_binding<'source, 'memory, 'resources, A>(
        fields: &ProductionFields<'_, 'source, 'memory, 'resources, A>,
        accepted: bool,
    ) -> Option<PreparedProductionBinding<'source, 'memory, 'resources, A>>
    where
        A: ResourceAdmission + ?Sized,
    {
        use ProductionField::{ProducingAttestation, Recipe};
        let needs_membership =
            accepted && fields.is_null(ProducingAttestation as usize) == Some(false);
        let fields = fields.remember_members_with_terminal::<Self, 2>(
            &[Recipe as usize, ProducingAttestation as usize],
            Recipe as usize,
        )?;
        Some(PreparedProductionBinding {
            fields,
            accepted,
            needs_membership,
        })
    }

    fn bind_original_prepared<'source, 'memory, 'resources, A, Measure>(
        row: CanonicalStoredRoot<'source, 'memory, 'resources, A, Self>,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        prepared: PreparedProductionBinding<'source, 'memory, 'resources, A>,
        (pending_reply, occupied): (u64, u64),
    ) -> Result<ControlFlow<(), BoundSource<'source, 'memory, 'resources, A>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        Measure: ProductionMeasure,
    {
        if !prepared.fields.has_terminal() {
            return Ok(
                Self::bind_prepared(&row, namespace, &prepared, pending_reply)?
                    .map_continue(|binding| (binding, row.identity_bytes(), row.memory())),
            );
        }
        let PreparedProductionBinding {
            fields,
            accepted,
            needs_membership,
        } = prepared;
        let recipe: BoundRecipe<'_, '_, '_, A> = row
            .bind_observed_terminal(fields)
            .ok_or(DerivedError::UnreportedSourceInspection)?;
        let retained = retained_production_reply::<
            Measure,
            PreparedProductionBinding<'_, '_, '_, A>,
            ProductionBinding,
        >();
        let document_bytes = size_of::<CanonicalStoredRoot<'_, '_, '_, A, Self>>();
        let vacant_document = document_bytes
            .checked_sub(size_of_val(&recipe))
            .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?
            as u64;
        // The compact proof takes the document's previous slot. The inspected
        // result still holds the measure and the flags until binding completes.
        let pending_reply = pending_reply
            .checked_add(retained.saturating_sub(occupied))
            .and_then(|unused| unused.checked_add(vacant_document))
            .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?;
        let ControlFlow::Continue((facts, grant)) = verify_bound_recipe(
            &recipe,
            namespace,
            needs_membership,
            pending_reply,
            |expected, actual| {
                Self::require_namespace(ProductionField::Recipe, expected, actual)
                    .map_err(row_failure)
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let binding = Self::complete_verified_binding(
            facts.key,
            accepted,
            (facts.bounds, facts.range),
            grant,
            || {
                let (replay, compact) = Self::following_attestation_bytes::<A>(pending_reply)?;
                let direct = compact <= replay
                    && recipe
                        .memory()
                        .admission()
                        .local_source_checkpoint_is_inert()
                    && recipe.following_is_text();
                let requested = if direct { compact } else { replay };
                let fallback_growth = replay - requested;
                let ControlFlow::Continue(mut frame) =
                    admit_attestation_frame(recipe.memory(), requested)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let read = if direct {
                    match recipe
                        .read_following_sha256_literal()
                        .map_err(super::super::stored_row::replay_source_failure)?
                    {
                        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                        ControlFlow::Continue(Some(attestation)) => {
                            return Ok(ControlFlow::Continue((Some(attestation), frame)));
                        }
                        ControlFlow::Continue(None) => {}
                    }
                    if fallback_growth != 0 {
                        let admitted = frame.grow(fallback_growth);
                        if precision_wire_model::projection_checkpoint()
                            .map_err(DerivedError::from)?
                            .is_break()
                        {
                            return Ok(ControlFlow::Break(()));
                        }
                        admitted.map_err(Into::<DerivedError>::into)?;
                    }
                    // The exact literal inspection completed without an identity.
                    recipe.with_following(|fields| Self::replay_attestation(&fields))
                } else {
                    recipe.with_following(|fields| Self::read_attestation(&fields))
                };
                Ok(read?.map_continue(|attestation| (attestation, frame)))
            },
        )?;
        Ok(binding.map_continue(|binding| (binding, recipe.identity_bytes(), recipe.memory())))
    }

    fn following_attestation_bytes<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
        pending_reply: u64,
    ) -> Result<(u64, u64), DerivedError> {
        // The proof no longer uses the hash's loan. The final binding
        // is still vacant while the temporary document is replayed.
        let replay = precision_wire_model::checked_workspace_size(
            0,
            &[
                BoundRecipe::<'_, '_, '_, A>::REPLAY_DOCUMENT_BYTES,
                size_of::<Result<ControlFlow<(), Option<InputIdentity>>, DerivedError>>(),
            ],
        )
        .map_err(DerivedError::from)?
        .saturating_sub(pending_reply);
        let replay = precision_wire_model::checked_workspace_size(
            replay,
            &[size_of::<ProductionFields<'_, '_, '_, '_, A>>()],
        )
        .map_err(DerivedError::from)?;
        let reading = BoundRecipe::<'_, '_, '_, A>::following_sha256_workspace().max(size_of::<
            Result<ControlFlow<(), Option<InputIdentity>>, DerivedError>,
        >());
        let compact =
            precision_wire_model::checked_workspace_size(reading as u64, &[size_of::<u64>()])
                .map_err(DerivedError::from)?
                .saturating_sub(pending_reply);
        Ok((replay, compact))
    }

    fn bind_prepared<'source, 'memory, 'resources, A>(
        row: &CanonicalStoredRoot<'source, 'memory, 'resources, A, Self>,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        prepared: &PreparedProductionBinding<'source, 'memory, 'resources, A>,
        pending_reply: u64,
    ) -> Result<ControlFlow<(), ProductionBinding>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        use ProductionField::Recipe;
        let recipe = if prepared.fields.has_terminal() {
            namespace_from_observed_record(
                row.memory(),
                || row.rebind_terminal(&prepared.fields),
                prepared.needs_membership,
                pending_reply,
            )
        } else {
            let recipe = row
                .rebind_terminal_member(&prepared.fields, Recipe as usize)
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            namespace_from_record(
                row.memory(),
                recipe,
                prepared.needs_membership,
                pending_reply,
            )
        };
        let ControlFlow::Continue((facts, grant)) = recipe? else {
            return Ok(ControlFlow::Break(()));
        };
        Self::complete_prepared_binding(namespace, prepared.accepted, facts, grant, || {
            let fields = row
                .rebind_terminal_members(&prepared.fields)
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            let ControlFlow::Continue(frame) =
                admit_attestation_frame(fields.memory(), size_of_val(&fields) as u64)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Ok(Self::read_attestation(&fields)?.map_continue(|attestation| (attestation, frame)))
        })
    }

    fn complete_prepared_binding<'memory, 'resources, A>(
        namespace: &[u8; NAMESPACE_KEY_LEN],
        accepted: bool,
        facts: StoredRecipeFacts,
        recipe_grant: MemoryReservation<'memory, 'resources, A>,
        read_attestation: impl FnOnce() -> Result<
            ControlFlow<
                (),
                (
                    Option<InputIdentity>,
                    MemoryReservation<'memory, 'resources, A>,
                ),
            >,
            DerivedError,
        >,
    ) -> Result<ControlFlow<(), ProductionBinding>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        Self::require_namespace(ProductionField::Recipe, namespace, facts.namespace)
            .map_err(row_failure)?;
        Self::complete_verified_binding(
            namespace,
            accepted,
            (facts.bounds, facts.range),
            recipe_grant,
            read_attestation,
        )
    }

    fn complete_verified_binding<'memory, 'resources, A>(
        namespace: &[u8; NAMESPACE_KEY_LEN],
        accepted: bool,
        (identity_bounds, recipe): (ResourceMembers, std::ops::Range<usize>),
        mut recipe_grant: MemoryReservation<'memory, 'resources, A>,
        read_attestation: impl FnOnce() -> Result<
            ControlFlow<
                (),
                (
                    Option<InputIdentity>,
                    MemoryReservation<'memory, 'resources, A>,
                ),
            >,
            DerivedError,
        >,
    ) -> Result<ControlFlow<(), ProductionBinding>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let carried =
            size_of::<(ResourceMembers, Range<usize>, MemoryReservation<'_, '_, A>)>() as u64;
        let released = recipe_grant.shrink(recipe_grant.retained_bytes() - carried);
        debug_assert!(released);

        let ControlFlow::Continue((attestation, _binding)) = read_attestation()? else {
            return Ok(ControlFlow::Break(()));
        };
        Self::require_execution_binding(|| namespace_from_digest(namespace), accepted, attestation)
            .map_err(|source| match source {
                ProductionBindingError::MissingAttestation { namespace } => {
                    crate::derived::DerivedAttestationError::Missing { namespace }.into()
                }
                other => row_failure(other),
            })?;
        drop(recipe_grant);
        Ok(ControlFlow::Continue(ProductionBinding {
            attestation,
            identity_bounds,
            recipe,
        }))
    }

    fn read_attestation<A>(
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> Result<ControlFlow<(), Option<InputIdentity>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        match ProductionField::ProducingAttestation.read_literal_identity(fields)? {
            ControlFlow::Continue(Some(identity)) => Ok(ControlFlow::Continue(Some(identity))),
            ControlFlow::Continue(None) => Self::replay_attestation(fields),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    fn replay_attestation<A>(
        fields: &ProductionFields<'_, '_, '_, '_, A>,
    ) -> Result<ControlFlow<(), Option<InputIdentity>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        ProductionField::ProducingAttestation
            .read::<Option<InputIdentity>, _, _>(fields, |context, value| match value {
                WireNode::Null => Ok(ControlFlow::Continue(None)),
                WireNode::Text(text) => InputIdentity::parse_source_text_in(text, context)
                    .map(|value| value.map_continue(Some))
                    .map_err(StoredReadRefusal::Identity),
                _ => Err(StoredReadRefusal::row(
                    ProductionBindingError::AttestationNotIdentity,
                )),
            })
            .map_err(Into::into)
    }

    fn require_namespace(
        field: ProductionField,
        expected: &[u8; NAMESPACE_KEY_LEN],
        actual: NamespaceId,
    ) -> Result<(), ProductionBindingError> {
        if actual.identity_ref().digest() != expected {
            return Err(ProductionBindingError::Namespace {
                field: field.name(),
                expected: namespace_from_digest(expected),
                actual,
            });
        }
        Ok(())
    }

    /// Requires producing evidence exactly when the source has an accepted execution revision.
    ///
    /// # Errors
    /// Original namespace with missing evidence or evidence without an accepted revision.
    pub(super) fn require_execution_binding(
        namespace: impl FnOnce() -> NamespaceId,
        accepted: bool,
        attestation: Option<InputIdentity>,
    ) -> Result<(), ProductionBindingError> {
        match (accepted, attestation.is_some()) {
            (true, false) => Err(ProductionBindingError::MissingAttestation {
                namespace: namespace(),
            }),
            (false, true) => Err(ProductionBindingError::AttestationWithoutReadRevision {
                namespace: namespace(),
            }),
            _ => Ok(()),
        }
    }
}

impl<Recipe: precision_wire_model::WireValue> NamespaceProduction<Recipe> {
    /// Complete immutable producing identity, including its separately owned attestation binding.
    ///
    /// # Errors
    /// Original hash-state admission or canonical identity emission refusal.
    pub(crate) fn identity_in(
        &self,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<EditionIdentity, DerivedError> {
        EditionIdentity::of_value(self, memory)
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ProductionBindingError {
    #[error("validated production namespace is not text")]
    NamespaceNotText,
    #[error("validated producing attestation binding is neither null nor identity text")]
    AttestationNotIdentity,
    #[error(
        "namespace {namespace:?} has a producing attestation without an accepted read revision"
    )]
    AttestationWithoutReadRevision { namespace: NamespaceId },
    #[error(
        "namespace {namespace:?} has an accepted read revision without a producing attestation"
    )]
    MissingAttestation { namespace: NamespaceId },
    #[error("production {field} namespace {actual:?} differs from requested {expected:?}")]
    Namespace {
        field: &'static str,
        expected: NamespaceId,
        actual: NamespaceId,
    },
    #[error("production identity {actual} differs from requested {expected}")]
    Identity {
        expected: InputIdentity,
        actual: InputIdentity,
    },
}

fn admit_attestation_frame<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let workspace = precision_wire_model::checked_workspace_size(
        bytes,
        &[size_of::<MemoryReservation<'_, '_, A>>()],
    )
    .map_err(DerivedError::from)?;
    let admitted = memory.reserve(workspace);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        admitted.map_err(Into::<DerivedError>::into)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::super::tests::production_fixture::production;
    use super::*;
    use precision_project_format::{encode_record, open_stored_object};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn ordered_production_members_preserve_the_canonical_refusal_order() {
        use precision_project_format::{StoredRootError, open_stored_root};
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let production = production(0);
        let bytes = encode_record(&production).unwrap();
        let open = |bytes: &[u8]| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, EmissionMode::Record, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        assert!(matches!(open(&bytes), Ok(ControlFlow::Continue(()))));
        let record = std::str::from_utf8(&bytes).unwrap();
        for (original, altered) in [
            (r#"{"bytes":"#, r#"{ "bytes":"#),
            (r#""recipe":{"artifact":"#, r#""recipe": {"artifact":"#),
            (r#"],"stage":"#, r#"], "stage":"#),
        ] {
            let with_space = record.replacen(original, altered, 1);
            assert_ne!(with_space, record);
            assert!(matches!(
                open(with_space.as_bytes()),
                Err(StoredRootError::NotCanonical)
            ));
        }
        let mut fields = serde_json::to_value(&production).unwrap();
        fields.as_object_mut().unwrap().remove("evidence");
        let missing_option = encode_record(&fields).unwrap();
        assert!(matches!(
            open(&missing_option),
            Err(StoredRootError::NotCanonical)
        ));
        assert!(matches!(
            open_stored_root::<NamespaceProduction, _>(
                &missing_option,
                EmissionMode::Record,
                &memory
            ),
            Err(StoredRootError::NotCanonical),
        ));

        let mut fields = serde_json::to_value(&production).unwrap();
        fields["memory"] = serde_json::Value::String(String::from("invalid"));
        let mut invalid = vec![b' '];
        invalid.extend_from_slice(&encode_record(&fields).unwrap());
        assert!(matches!(
            open(&invalid),
            Err(StoredRootError::Model {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 5,
                    source: NamespaceProductionSourceError::Field6 { .. },
                }),
            })
        ));
        fields["unknown_after_memory"] = serde_json::Value::Null;
        assert!(matches!(
            open(&encode_record(&fields).unwrap()),
            Err(StoredRootError::Model {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 5,
                    source: NamespaceProductionSourceError::Field6 { .. },
                }),
            })
        ));
        invalid.push(b'x');
        assert!(matches!(
            open(&invalid),
            Err(StoredRootError::Source { .. })
        ));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn production_measures_keep_the_full_model_number_and_nested_field_refusals() {
        use precision_project_format::open_stored_root;

        let production = production(0);
        let template = String::from_utf8(encode_record(&production).unwrap()).unwrap();
        let field = format!("\"bytes\":{}", production.bytes);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            for literal in [
                "0",
                "17",
                "9007199254740991",
                "9007199254740992",
                "-0",
                "-1",
                "1e0",
                "1.5",
                "\"1\"",
            ] {
                let bytes = template.replacen(&field, &format!("\"bytes\":{literal}"), 1);
                let actual = open_stored_object::<NamespaceProduction, _, 10>(
                    bytes.as_bytes(),
                    mode,
                    &memory,
                )
                .map(|flow| flow.map_continue(drop));
                let expected =
                    open_stored_root::<NamespaceProduction, _>(bytes.as_bytes(), mode, &memory)
                        .map(|flow| flow.map_continue(drop));
                assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{literal}");
                if matches!(literal, "0" | "17" | "9007199254740991") {
                    assert!(matches!(actual, Ok(ControlFlow::Continue(()))));
                }
            }
            for member in ["claims", "refusals", "return_reads"] {
                let mut row = serde_json::to_value(&production).unwrap();
                row["counts"][member] = serde_json::json!("invalid count");
                let bytes = encode_record(&row).unwrap();
                let actual =
                    open_stored_object::<NamespaceProduction, _, 10>(&bytes, mode, &memory)
                        .unwrap_err();
                let expected =
                    open_stored_root::<NamespaceProduction, _>(&bytes, mode, &memory).unwrap_err();
                assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{member}");
            }
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn observed_terminal_recipe_uses_the_same_owned_namespace_oracle() {
        use precision_project_format::{StoredMemberLocations, StoredObjectObservation};

        let production = production(0);
        let bytes = encode_record(&production).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut observation = StoredObjectObservation::<10, NamespaceProduction>::default();
        let locations = size_of::<
            StoredTerminalLocations<'_, '_, '_, ResourceBounds, NamespaceProduction, 10, 2>,
        >();
        assert!(locations <= size_of::<StoredMemberLocations<'_, '_, '_, ResourceBounds, 10, 2>>());
        let reply = size_of_val(&observation) + locations;
        let result = memory.reserve(reply as u64).unwrap();
        let loan = observation.in_pending_result(reply, &result);
        let root = memory.reserve(size_of_val(&loan) as u64).unwrap();
        let ControlFlow::Continue((row, _root, locations)) =
            inspect_stored_object_with_admitted_observation_in::<
                NamespaceProduction,
                _,
                AttestationOwnerMeasure,
                10,
                _,
            >(
                &bytes,
                EmissionMode::Record,
                root,
                &ProductionField::NAMES,
                loan,
                |_, replay, _| {
                    let mut locations = None;
                    let projected = replay(&mut |fields| {
                        assert_eq!(
                            fields.is_null(ProductionField::Namespace as usize),
                            Some(false)
                        );
                        assert!(fields.is_null(ProductionField::Mapping as usize).is_none());
                        locations = fields
                            .remember_members_with_terminal::<NamespaceProduction, 2>(
                                &[
                                    ProductionField::Recipe as usize,
                                    ProductionField::ProducingAttestation as usize,
                                ],
                                ProductionField::Recipe as usize,
                            );
                        ControlFlow::Continue(())
                    })
                    .unwrap();
                    assert_eq!(projected, Projection::Completed);
                    locations.unwrap()
                },
            )
            .unwrap()
        else {
            panic!("the original production stopped");
        };
        assert!(
            locations.has_terminal(),
            "the canonical recipe was observed"
        );
        let flow =
            namespace_from_observed_record(&memory, || row.rebind_terminal(&locations), true, 0)
                .unwrap();
        let ControlFlow::Continue((facts, recipe_frame)) = flow else {
            panic!("the recipe stopped");
        };
        assert_eq!(facts.namespace, production.recipe.namespace().unwrap());
        assert_eq!(
            &bytes[facts.range],
            encode_record(&production.recipe).unwrap().as_slice()
        );
        drop(recipe_frame);

        let terminal: BoundRecipe<'_, '_, '_, _> = row.bind_observed_terminal(locations).unwrap();
        let key = facts.namespace.identity_ref().digest();
        assert_bound_recipe(&terminal, key, &bytes, &production.recipe, &memory);
    }

    fn assert_bound_recipe(
        terminal: &BoundRecipe<'_, '_, '_, ResourceBounds>,
        key: &[u8; NAMESPACE_KEY_LEN],
        bytes: &[u8],
        recipe: &DerivedRecipe,
        memory: &ScopedMemory<'_, ResourceBounds>,
    ) {
        let reply_bytes = BoundRecipe::<'_, '_, '_, ResourceBounds>::FIELD_BYTES_WORKSPACE
            .max(size_of::<Option<&[u8]>>()) as u64;
        let reply = memory.reserve(reply_bytes).unwrap();
        let verify = |expected: &[u8; NAMESPACE_KEY_LEN], actual| {
            NamespaceProduction::require_namespace(ProductionField::Recipe, expected, actual)
                .map_err(row_failure)
        };
        let ControlFlow::Continue((bound, frame)) =
            verify_bound_recipe(terminal, key, true, reply.retained_bytes(), verify).unwrap()
        else {
            panic!("the bound recipe stopped");
        };
        assert_eq!(bound.key, key);
        assert_eq!(
            &bytes[bound.range],
            encode_record(recipe).unwrap().as_slice()
        );
        drop(frame);

        let other = InputIdentity::of_content(b"mismatched semantic recipe key");
        assert!(matches!(
            verify_bound_recipe(
                terminal,
                other.digest(),
                true,
                reply.retained_bytes(),
                verify
            ),
            Err(DerivedError::StoredRow(_))
        ));
        drop(reply);
    }

    #[test]
    fn compact_recipe_fields_preserve_the_original_checked_model() {
        use precision_project_format::open_stored_root;

        let production = production(0);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for (member, value, valid) in [
            ("/recipe/mapping", serde_json::json!("g".repeat(64)), false),
            (
                "/recipe/decoder/configuration",
                serde_json::json!("abc"),
                false,
            ),
            (
                "/recipe/decoder/declared_semantics",
                serde_json::json!(true),
                false,
            ),
            ("/recipe/stage", serde_json::json!("unknown_stage"), false),
            (
                "/recipe/request/minimum_string_characters",
                serde_json::json!(u32::MAX),
                true,
            ),
            (
                "/recipe/request/minimum_string_characters",
                serde_json::json!(u64::from(u32::MAX) + 1),
                false,
            ),
        ] {
            let mut row = serde_json::to_value(&production).unwrap();
            *row.pointer_mut(member).unwrap() = value;
            let bytes = encode_record(&row).unwrap();
            let actual = open_stored_object::<NamespaceProduction, _, 10>(
                &bytes,
                EmissionMode::Record,
                &memory,
            )
            .map(|flow| flow.map_continue(drop));
            let expected =
                open_stored_root::<NamespaceProduction, _>(&bytes, EmissionMode::Record, &memory)
                    .map(|flow| flow.map_continue(drop));
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{member}");
            assert_eq!(
                matches!(actual, Ok(ControlFlow::Continue(()))),
                valid,
                "{member}"
            );
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn nested_scope_models_keep_the_original_array_ordinal_before_canonical_comparison() {
        use precision_claims::{FactKind, OutputScope};
        use precision_project_format::{StoredRootError, open_stored_root};
        use precision_wire_model::{SequenceModelError, SourceModel};
        use std::{collections::BTreeSet, error::Error};

        type ScopeFailure = SequenceModelError<<OutputScope as SourceModel>::Error>;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut production = production(0);
        let address = OutputScope::Address {
            input: production.recipe.request.input,
            stage: production.recipe.stage,
            kinds: BTreeSet::from([FactKind::Name, FactKind::CallTargets]),
        };
        let types = OutputScope::Types {
            types: BTreeSet::from([precision_types::TypeId::from_digest([7; 32])]),
            kinds: BTreeSet::from([FactKind::Comment]),
        };
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            for scopes in [vec![], vec![types.clone(), address.clone()]] {
                production.recipe.scope = scopes;
                let bytes = encode_record(&production).unwrap();
                assert!(
                    open_stored_object::<NamespaceProduction, _, 10>(&bytes, mode, &memory)
                        .unwrap()
                        .is_continue()
                );
                assert!(
                    open_stored_root::<NamespaceProduction, _>(&bytes, mode, &memory)
                        .unwrap()
                        .is_continue()
                );
            }
        }

        let mut broken = serde_json::to_value(&production).unwrap();
        broken["recipe"]["scope"] = serde_json::json!([address, {"types": [], "kinds": []}]);
        let mut invalid = encode_record(&broken).unwrap();
        let opening = b"\"scope\":[{";
        let first = invalid
            .windows(opening.len())
            .position(|bytes| bytes == opening)
            .unwrap();
        invalid.insert(first + opening.len() - 1, b' ');
        let open = |bytes: &[u8]| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, EmissionMode::Record, &memory)
                .map(|result| result.map_continue(drop))
        };
        let refused = open(&invalid).unwrap_err();
        assert!(matches!(
            &refused,
            StoredRootError::Model {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 9,
                    source: NamespaceProductionSourceError::Field1 { .. },
                }),
            }
        ));
        let original = std::iter::successors(Some(&refused as &(dyn Error + 'static)), |cause| {
            (*cause).source()
        })
        .find_map(|cause| cause.downcast_ref::<ScopeFailure>());
        assert!(matches!(
            original,
            Some(ScopeFailure::Elements(CollectionSourceError::Element {
                index: 1,
                ..
            }))
        ));

        invalid.push(b'x');
        assert!(matches!(
            open(&invalid),
            Err(StoredRootError::Source { .. })
        ));
        broken["recipe"]["scope"] = serde_json::json!({});
        let invalid = encode_record(&broken).unwrap();
        let refused = open(&invalid).unwrap_err();
        let shape = std::iter::successors(Some(&refused as &(dyn Error + 'static)), |cause| {
            (*cause).source()
        })
        .find_map(|cause| cause.downcast_ref::<ScopeFailure>());
        assert!(matches!(shape, Some(ScopeFailure::Shape(_))));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_scope_fields_match_staged_payload_causes_and_legacy_forms() {
        use precision_project_format::{StoredRootError, open_stored_root};
        use serde_json::{Value, json};

        let control = production(0);
        let input = serde_json::to_value(control.recipe.request.input).unwrap();
        let types_id = serde_json::to_value(precision_types::TypeId::from_digest([7; 32])).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut row = serde_json::to_value(&control).unwrap();
        let detached = |bytes: &[u8], mode| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, mode, &memory)
                .map(|result| result.map_continue(drop))
        };
        let ordinary = |bytes: &[u8], mode| {
            open_stored_root::<NamespaceProduction, _>(bytes, mode, &memory)
                .map(|result| result.map_continue(drop))
        };

        let address = |kinds: Value, stage: Value| json!({"input": input, "kinds": kinds, "scope": "address", "stage": stage});
        let types =
            |kinds: Value, types: Value| json!({"kinds": kinds, "scope": "types", "types": types});
        for scope in [
            address(json!([{"name": null}]), json!({"runtime_image": null})),
            json!(["address", input, "runtime_image", ["name"]]),
            json!(["types", [types_id], ["name"]]),
        ] {
            row["recipe"]["scope"] = json!([scope]);
            let bytes = encode_record(&row).unwrap();
            for mode in [EmissionMode::Record, EmissionMode::Identity] {
                assert!(matches!(
                    detached(&bytes, mode),
                    Err(StoredRootError::NotCanonical)
                ));
                assert!(matches!(
                    ordinary(&bytes, mode),
                    Err(StoredRootError::NotCanonical)
                ));
            }
        }

        for scope in [
            address(json!(["unknown_kind"]), json!("runtime_image")),
            address(json!(["comment", "name"]), json!("runtime_image")),
            address(
                json!(["comment", "name", "unknown_kind"]),
                json!("runtime_image"),
            ),
            types(json!(["name", "name", "unknown_kind"]), json!([types_id])),
            address(json!(["name"]), json!("unknown_stage")),
            address(json!(["name", "name"]), json!("runtime_image")),
            types(json!(["name"]), json!(["wrong_digested_type"])),
            types(json!([0]), json!([types_id])),
        ] {
            row["recipe"]["scope"] = json!([scope]);
            let bytes = encode_record(&row).unwrap();
            let expected = ordinary(&bytes, EmissionMode::Record).unwrap_err();
            let actual = detached(&bytes, EmissionMode::Record).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{scope}");
        }
        let wide = String::from_utf8(encode_record(&row).unwrap())
            .unwrap()
            .replace(r#""kinds":[0]"#, r#""kinds":[18446744073709551615]"#);
        let expected = ordinary(wide.as_bytes(), EmissionMode::Record).unwrap_err();
        let actual = detached(wide.as_bytes(), EmissionMode::Record).unwrap_err();
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));

        let kinds: Vec<_> = precision_claims::FactKind::ALL
            .into_iter()
            .map(precision_claims::FactKind::name)
            .collect();
        row["recipe"]["scope"] = json!([
            address(json!(kinds), json!("runtime_image")),
            types(json!(kinds), json!([types_id]))
        ]);
        let bytes = encode_record(&row).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert!(detached(&bytes, mode).unwrap().is_continue());
            assert!(ordinary(&bytes, mode).unwrap().is_continue());
        }
        let escaped = String::from_utf8(bytes)
            .unwrap()
            .replace(r#""kinds":["name""#, r#""kinds":["na\u006de""#);
        assert!(matches!(
            detached(escaped.as_bytes(), EmissionMode::Record),
            Err(StoredRootError::NotCanonical)
        ));
        assert!(matches!(
            ordinary(escaped.as_bytes(), EmissionMode::Record),
            Err(StoredRootError::NotCanonical)
        ));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn nested_scope_prefix_stop_precedes_lexical_scan_admission() {
        use precision_wire_model::{
            TypedFailureBoundaryError, TypedFailureCapture, with_typed_failure_scope,
        };

        use crate::derived::tests::support::RecordingAdmission;

        struct StopOnPrefix<'call, 'memory, 'resources> {
            capture: &'call TypedFailureCapture,
            memory: &'memory ScopedMemory<'resources, RecordingAdmission>,
            at_prefix: Option<u64>,
        }

        impl EmissionSink for StopOnPrefix<'_, '_, '_> {
            fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
                assert_eq!(bytes, b"[");
                assert!(self.at_prefix.is_none());
                let admitted = self.memory.retained_bytes();
                self.at_prefix = Some(admitted);
                self.memory.admission().peak.set(admitted);
                assert_eq!(self.capture.capture(), Ok(true));
                Ok(())
            }
        }

        let recipe = production(0).recipe;
        let bytes = encode_record(&recipe).unwrap();
        let admission = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let row = open_stored_object::<DerivedRecipe, _, 11>(&bytes, EmissionMode::Record, &memory)
            .unwrap()
            .continue_value()
            .unwrap();
        let projected = row
            .with_source_members(&["scope"], &mut |members| {
                let stopped = with_typed_failure_scope(|capture| {
                    let mut sink = StopOnPrefix {
                        capture,
                        memory: &memory,
                        at_prefix: None,
                    };
                    assert_eq!(
                        members
                            .project_output_scopes(0, Some((EmissionMode::Record, &mut sink)))
                            .unwrap(),
                        Some(Projection::Stopped),
                    );
                    assert_eq!(sink.at_prefix, Some(admission.peak.get()));
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(stopped, Err(TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted)
                );
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_read_revision_preserves_optional_and_indexed_refusals() {
        use precision_project_format::open_stored_root;
        use serde_json::{Value, json};

        let fixture = production(0);
        assert!(fixture.read_revision.is_some());
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let detached = |bytes: &[u8], mode| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let ordinary = |bytes: &[u8], mode| {
            open_stored_root::<NamespaceProduction, _>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let mut row = serde_json::to_value(&fixture).unwrap();
        let revision = row["read_revision"].clone();
        let mut largest = revision.clone();
        largest["canonical"] = json!(u64::MAX.to_string());
        largest["derived"] = json!("0");
        for value in [revision.clone(), largest, Value::Null] {
            row["read_revision"] = value;
            let bytes = encode_record(&row).unwrap();
            for mode in [EmissionMode::Record, EmissionMode::Identity] {
                assert!(detached(&bytes, mode).unwrap().is_continue());
                assert!(ordinary(&bytes, mode).unwrap().is_continue());
            }
        }

        let mut invalid_revision = revision.clone();
        invalid_revision["derived"] = json!("invalid sequence");
        invalid_revision["incarnation"] = json!("invalid incarnation");
        let mut invalid_view = revision.clone();
        invalid_view["view"] = json!("invalid view");
        let mut omitted = revision.clone();
        omitted.as_object_mut().unwrap().remove("canonical");
        let mut oversized = revision.clone();
        oversized["canonical"] = json!("18446744073709551616");
        let mut padded = revision.clone();
        padded["derived"] = json!("01");
        let mut signed = revision.clone();
        signed["derived"] = json!("+1");
        let mut numeric = revision;
        numeric["derived"] = json!(3);
        for candidate in [
            invalid_revision,
            invalid_view,
            omitted,
            oversized,
            padded,
            signed,
            numeric,
        ] {
            row["read_revision"] = candidate;
            let bytes = encode_record(&row).unwrap();
            let expected = ordinary(&bytes, EmissionMode::Record).unwrap_err();
            let actual = detached(&bytes, EmissionMode::Record).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_request_preserves_producer_and_indexed_entry_refusals() {
        use precision_project_format::open_stored_root;
        use serde_json::json;

        let mut fixture = production(0);
        fixture.recipe.request.additional_entries =
            vec![precision_binary_model::VirtualAddress::new(0x1234)];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let detached = |bytes: &[u8], mode| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let ordinary = |bytes: &[u8], mode| {
            open_stored_root::<NamespaceProduction, _>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let bytes = encode_record(&fixture).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert!(detached(&bytes, mode).unwrap().is_continue());
            assert!(ordinary(&bytes, mode).unwrap().is_continue());
        }

        let mut invalid = serde_json::to_value(&fixture).unwrap();
        invalid["recipe"]["request"]["producer"]["name"] = json!("");
        invalid["recipe"]["request"]["producer"]["version"] = json!("");
        let mut missing_name = invalid.clone();
        missing_name["recipe"]["request"]["producer"]
            .as_object_mut()
            .unwrap()
            .remove("name");
        let mut invalid_entry = invalid.clone();
        invalid_entry["recipe"]["request"]["additional_entries"]
            .as_array_mut()
            .unwrap()
            .push(json!("invalid"));
        for candidate in [invalid, missing_name, invalid_entry] {
            let bytes = encode_record(&candidate).unwrap();
            let expected = ordinary(&bytes, EmissionMode::Record).unwrap_err();
            let actual = detached(&bytes, EmissionMode::Record).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_cache_identity_preserves_configuration_and_producer_refusals() {
        use precision_project_format::open_stored_root;
        use serde_json::json;

        let fixture = production(0);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let detached = |bytes: &[u8], mode| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let ordinary = |bytes: &[u8], mode| {
            open_stored_root::<NamespaceProduction, _>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let bytes = encode_record(&fixture).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert!(detached(&bytes, mode).unwrap().is_continue());
            assert!(ordinary(&bytes, mode).unwrap().is_continue());
        }

        let mut invalid = serde_json::to_value(&fixture).unwrap();
        invalid["recipe"]["identity"]["producer"]["name"] = json!("");
        invalid["recipe"]["identity"]["producer"]["version"] = json!("");
        let mut invalid_configuration = invalid.clone();
        invalid_configuration["recipe"]["identity"]["configuration"] = json!("invalid digest");
        let mut incomplete_producer = invalid.clone();
        incomplete_producer["recipe"]["identity"]["producer"]
            .as_object_mut()
            .unwrap()
            .remove("name");
        for candidate in [invalid, invalid_configuration, incomplete_producer] {
            let bytes = encode_record(&candidate).unwrap();
            let expected = ordinary(&bytes, EmissionMode::Record).unwrap_err();
            let actual = detached(&bytes, EmissionMode::Record).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_provider_fields_preserve_direct_and_optional_model_errors() {
        use precision_bounded_text::TextKind;
        use precision_project_format::{StoredRootError, open_stored_root};
        use precision_reproducibility::ArtifactIdentityKind;
        use serde_json::json;

        let fixture = production(2);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut valid = serde_json::to_value(&fixture).unwrap();
        let descriptor = valid["recipe"]["decoder"].clone();
        valid["recipe"]["metadata"] = descriptor.clone();
        valid["recipe"]["artifact"] = json!("résolveur Ω");
        let detached = |bytes: &[u8], mode| {
            open_stored_object::<NamespaceProduction, _, 10>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let ordinary = |bytes: &[u8], mode| {
            open_stored_root::<NamespaceProduction, _>(bytes, mode, &memory)
                .map(|verdict| verdict.map_continue(drop))
        };
        let bytes = encode_record(&valid).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert!(detached(&bytes, mode).unwrap().is_continue());
            assert!(ordinary(&bytes, mode).unwrap().is_continue());
            let escaped = std::str::from_utf8(&bytes)
                .unwrap()
                .replace("résolveur", r"r\u00e9solveur");
            assert!(matches!(
                detached(escaped.as_bytes(), mode),
                Err(StoredRootError::NotCanonical)
            ));
            assert!(matches!(
                ordinary(escaped.as_bytes(), mode),
                Err(StoredRootError::NotCanonical)
            ));
            for artifact in [
                json!(""),
                json!(" leading"),
                json!("line\nbreak"),
                json!(7),
                json!("x".repeat(ArtifactIdentityKind::MAX_BYTES + 1)),
            ] {
                let mut invalid = valid.clone();
                invalid["recipe"]["artifact"] = artifact;
                let bytes = encode_record(&invalid).unwrap();
                let actual = detached(&bytes, mode).unwrap_err();
                let expected = ordinary(&bytes, mode).unwrap_err();
                assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
            }
        }
        for provider in ["decoder", "load_origin", "metadata"] {
            let mut invalid = valid.clone();
            invalid["recipe"][provider] = descriptor.clone();
            invalid["recipe"][provider]["frozen_inputs"]
                .as_array_mut()
                .unwrap()
                .push(json!("invalid"));
            invalid["recipe"][provider]["version"] = json!("");
            let bytes = encode_record(&invalid).unwrap();
            let actual = detached(&bytes, EmissionMode::Record).unwrap_err();
            let expected = ordinary(&bytes, EmissionMode::Record).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{provider}");

            let mut legacy = valid.clone();
            legacy["recipe"][provider]
                .as_object_mut()
                .unwrap()
                .remove("declared_semantics");
            let bytes = encode_record(&legacy).unwrap();
            assert!(matches!(
                detached(&bytes, EmissionMode::Record),
                Err(StoredRootError::NotCanonical)
            ));
            assert!(matches!(
                ordinary(&bytes, EmissionMode::Record),
                Err(StoredRootError::NotCanonical)
            ));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn declared_scope_reports_stop_at_the_closing_delimiter() {
        use precision_claims::{FactKind, OutputScope};
        use precision_project_format::open_stored_root;
        use precision_wire_model::{
            TypedFailureBoundaryError, TypedFailureCapture, with_typed_failure_scope,
        };

        #[derive(Debug, Serialize, WireModel, WireSource)]
        #[wire(view = EnvelopeView)]
        #[wire_source(error = EnvelopeSourceError)]
        struct Envelope {
            scope: OutputScope,
        }

        struct StopAtClose<'call> {
            capture: &'call TypedFailureCapture,
            closed: bool,
        }

        impl EmissionSink for StopAtClose<'_> {
            fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
                assert!(!self.closed);
                if bytes == b"}" {
                    self.closed = true;
                    assert_eq!(self.capture.capture(), Ok(true));
                }
                Ok(())
            }
        }

        let recipe = production(0).recipe;
        let bytes = encode_record(&Envelope {
            scope: OutputScope::Address {
                input: recipe.request.input,
                stage: recipe.stage,
                kinds: std::collections::BTreeSet::from([FactKind::Name]),
            },
        })
        .unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let row = open_stored_root::<Envelope, _>(&bytes, EmissionMode::Record, &memory)
            .unwrap()
            .continue_value()
            .unwrap();
        let projected = row
            .with_source_members(&["scope"], &mut |members| {
                let stopped = with_typed_failure_scope(|capture| {
                    let mut sink = StopAtClose {
                        capture,
                        closed: false,
                    };
                    assert_eq!(
                        members
                            .project_object::<OutputScope, 4>(
                                0,
                                Some((EmissionMode::Record, &mut sink))
                            )
                            .unwrap(),
                        Some(Projection::Stopped),
                    );
                    assert!(sink.closed);
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(stopped, Err(TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted)
                );
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_execution_binding_preserves_existing_typed_causes_in_both_directions() {
        use std::error::Error;

        for accepted in [false, true] {
            let mut value = production(0);
            if accepted {
                value.producing_attestation = None;
            } else {
                value.read_revision = None;
            }
            let bytes = encode_record(&value).unwrap();
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let identity = value.identity_in(&memory).unwrap();
            let failure =
                NamespaceProduction::validate_binding(&bytes, value.namespace, identity, &memory)
                    .unwrap_err();
            if accepted {
                assert!(matches!(failure, DerivedError::Attestation(_)));
            } else {
                assert!(matches!(failure, DerivedError::StoredRow(_)));
            }
            let mut cause: &(dyn Error + 'static) = &failure;
            loop {
                if accepted {
                    if let Some(crate::DerivedAttestationError::Missing { namespace }) =
                        cause.downcast_ref::<crate::DerivedAttestationError>()
                    {
                        assert_eq!(*namespace, value.namespace);
                        break;
                    }
                } else if let Some(ProductionBindingError::AttestationWithoutReadRevision {
                    namespace,
                }) = cause.downcast_ref::<ProductionBindingError>()
                {
                    assert_eq!(*namespace, value.namespace);
                    break;
                }
                cause = cause
                    .source()
                    .expect("the original producing binding cause remains walkable");
            }
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn fixed_source_facts_do_not_construct_historical_recipe_metadata() {
        let production = production(1_000);
        let bytes = encode_record(&production).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
        assert!(bytes.len() > usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap());
        let expected_identity = production.identity_in(&ScopedMemory::new(&bounds)).unwrap();
        let admission = crate::derived::tests::support::RecordingAdmission {
            bounds,
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let allocations = allocation_counter::measure(|| {
            let ControlFlow::Continue((facts, attestation)) =
                NamespaceProduction::read_bound_source(
                    &bytes,
                    production.namespace,
                    expected_identity,
                    &memory,
                )
                .unwrap()
            else {
                panic!("unexpected stop")
            };
            assert_eq!(facts.measures().counts, production.counts);
            assert_eq!(facts.content_digest(), production.content_digest);
            assert_eq!(attestation.attestation, production.producing_attestation);
            assert!(memory.retained_bytes() > 0);
        });
        println!(
            "immutable production source bytes={}, workspace={}, allocation={allocations:?}",
            bytes.len(),
            admission.peak.get()
        );
        assert!(allocations.bytes_max < 1024, "{allocations:?}");
        assert_eq!(memory.retained_bytes(), 0);
        let peak = admission.peak.get();
        let held = memory
            .reserve(bounds.limit(ResourceBound::PassMemory))
            .unwrap();
        assert!(matches!(
            NamespaceProduction::read_bound_source(
                &bytes,
                production.namespace,
                expected_identity,
                &memory
            ),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }))
        ));
        drop(held);
        for limit in [peak - 1, peak] {
            let limited = crate::derived::tests::support::RecordingAdmission {
                bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
                peak: std::cell::Cell::new(0),
            };
            let memory = ScopedMemory::new(&limited);
            let outcome = NamespaceProduction::read_bound_source(
                &bytes,
                production.namespace,
                expected_identity,
                &memory,
            );
            if limit == peak {
                let ControlFlow::Continue((facts, attestation)) = outcome.unwrap() else {
                    panic!("unexpected stop");
                };
                assert_eq!(facts.measures().counts, production.counts);
                assert_eq!(attestation.attestation, production.producing_attestation);
            } else {
                assert!(matches!(
                    outcome,
                    Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: actual_limit,
                        attempted,
                    })) if actual_limit == limit && attempted == peak
                ));
            }
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn metadata_retains_only_its_facts_and_checks_the_complete_production_shape() {
        use crate::derived::storage::namespace_measures::{
            AttestationOwnerMeasure, NamespaceMetadataMeasures, ProductionDigest,
        };

        let production = production(0);
        let bytes = encode_record(&production).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let identity = production.identity_in(&memory).unwrap();
        let ControlFlow::Continue((full, full_binding)) =
            NamespaceProduction::read_bound_source(&bytes, production.namespace, identity, &memory)
                .unwrap()
        else {
            panic!("complete production lookup stopped")
        };
        let full_bytes = memory.retained_bytes();
        let expected = (
            &full_binding.attestation,
            &full_binding.identity_bounds,
            &full_binding.recipe,
        );
        drop(full);

        let ControlFlow::Continue((metadata, binding)) =
            NamespaceProduction::read_projected_source::<_, NamespaceMetadataMeasures>(
                &bytes,
                production.namespace,
                identity,
                &memory,
            )
            .unwrap()
        else {
            panic!("metadata production lookup stopped")
        };
        assert_eq!(
            metadata.measures().content_digest(),
            production.content_digest
        );
        assert_eq!(
            metadata.measures().read_revision_present(),
            production.read_revision.is_some()
        );
        assert_eq!(
            (
                &binding.attestation,
                &binding.identity_bounds,
                &binding.recipe
            ),
            expected
        );
        let metadata_bytes = memory.retained_bytes();
        assert!(metadata_bytes < full_bytes);
        drop(metadata);

        let ControlFlow::Continue((owner, binding)) =
            NamespaceProduction::read_projected_source::<_, AttestationOwnerMeasure>(
                &bytes,
                production.namespace,
                identity,
                &memory,
            )
            .unwrap()
        else {
            panic!("attestation owner lookup stopped")
        };
        assert_eq!(
            owner.measures().read_revision_present(),
            production.read_revision.is_some()
        );
        assert_eq!(
            (
                &binding.attestation,
                &binding.identity_bounds,
                &binding.recipe
            ),
            expected
        );
        let owner_bytes = memory.retained_bytes();
        assert!(owner_bytes < metadata_bytes);
        drop(owner);

        assert_inline_owner(&bytes, &production, identity, &full_binding, &memory);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
        eprintln!(
            "attestation owner retains {owner_bytes} bytes, metadata {metadata_bytes}, complete role {full_bytes}"
        );
    }

    fn assert_malformed_production(
        production: &NamespaceProduction,
        identity: EditionIdentity,
        memory: &ScopedMemory<'_, ResourceBounds>,
    ) {
        use crate::derived::storage::namespace_measures::{
            AttestationOwnerMeasure, NamespaceMetadataMeasures,
        };
        let mut malformed = serde_json::to_value(production).unwrap();
        malformed["counts"]["claims"] = serde_json::json!("not an item count");
        let malformed = encode_record(&malformed).unwrap();
        let complete = NamespaceProduction::read_bound_source(
            &malformed,
            production.namespace,
            identity,
            memory,
        )
        .unwrap_err();
        let by_metadata =
            NamespaceProduction::read_projected_source::<_, NamespaceMetadataMeasures>(
                &malformed,
                production.namespace,
                identity,
                memory,
            )
            .unwrap_err();
        assert_eq!(format!("{by_metadata:?}"), format!("{complete:?}"));
        let mut bad_digest = serde_json::to_value(production).unwrap();
        bad_digest["content_digest"] = serde_json::json!("not a source digest");
        let bad_digest = encode_record(&bad_digest).unwrap();
        let complete = NamespaceProduction::read_bound_source(
            &bad_digest,
            production.namespace,
            identity,
            memory,
        )
        .unwrap_err();
        let by_owner = NamespaceProduction::read_projected_result::<_, AttestationOwnerMeasure>(
            &bad_digest,
            production.namespace.identity_ref().digest(),
            identity.digest(),
            memory,
            (0, || None),
        )
        .unwrap_err();
        assert_eq!(format!("{by_owner:?}"), format!("{complete:?}"));
    }

    fn assert_inline_owner(
        bytes: &[u8],
        production: &NamespaceProduction,
        identity: EditionIdentity,
        full_binding: &ProductionBinding,
        memory: &ScopedMemory<'_, ResourceBounds>,
    ) {
        use crate::derived::storage::namespace_measures::AttestationOwnerMeasure;
        type InlineReply =
            Result<ControlFlow<(), (AttestationOwnerMeasure, ProductionBinding)>, DerivedError>;
        let expected = (
            &full_binding.attestation,
            &full_binding.identity_bounds,
            &full_binding.recipe,
        );
        let inline_bytes = size_of::<InlineReply>() as u64;
        let inline = memory.reserve(inline_bytes).unwrap();
        {
            let mut observation = None;
            let observation = &mut observation;
            let inline = &inline;
            let occupy_reply = move || {
                let observation = observation;
                Some(
                    observation
                        .insert(precision_project_format::StoredObjectObservation::default())
                        .in_pending_result(size_of::<InlineReply>(), inline)
                        .expect("the reserved reply can hold the original grammar's coordinates"),
                )
            };
            let spare = inline_bytes.saturating_sub(size_of_val(&occupy_reply) as u64);
            let ControlFlow::Continue((owner, binding)) =
                NamespaceProduction::read_projected_result::<_, AttestationOwnerMeasure>(
                    bytes,
                    production.namespace.identity_ref().digest(),
                    identity.digest(),
                    memory,
                    (spare, occupy_reply),
                )
                .unwrap()
            else {
                panic!("inline attestation owner stopped")
            };
            assert_eq!(
                owner.read_revision_present(),
                production.read_revision.is_some()
            );
            assert_eq!(
                (
                    &binding.attestation,
                    &binding.identity_bounds,
                    &binding.recipe
                ),
                expected
            );
            assert_eq!(memory.retained_bytes(), 32 + inline_bytes);
        }

        assert_malformed_production(production, identity, memory);
        drop(inline);
        assert_eq!(memory.retained_bytes(), 32);
    }

    #[test]
    fn complete_producing_binding_rejects_equal_payload_attestation_substitution() {
        let mut production = production(0);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let original = production.identity_in(&memory).unwrap();
        let content_digest = production.content_digest;
        production.producing_attestation = Some(InputIdentity::of_content(b"other capacities"));
        let observed = production.identity_in(&memory).unwrap();
        assert_ne!(observed, original);
        assert_eq!(production.content_digest, content_digest);
        let bytes = encode_record(&production).unwrap();
        let failure =
            NamespaceProduction::validate_binding(&bytes, production.namespace, original, &memory)
                .unwrap_err();
        let DerivedError::StoredRow(source) = failure else {
            panic!("{failure:?}")
        };
        assert!(matches!(
            source.downcast_ref::<ProductionBindingError>(),
            Some(ProductionBindingError::Identity { expected, actual })
                if *expected == original.identity() && *actual == observed.identity()
        ));
        assert_eq!(
            NamespaceProduction::validate_binding(&bytes, production.namespace, observed, &memory)
                .unwrap(),
            ControlFlow::Continue(production.producing_attestation)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_matching_declared_owner_and_digest_do_not_replace_actual_recipe_ownership() {
        let mut production = production(0);
        let actual = production.namespace;
        let substituted = NamespaceId::new(InputIdentity::of_content(b"different namespace"));
        production.namespace = substituted;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let identity = production.identity_in(&memory).unwrap();
        let bytes = encode_record(&production).unwrap();
        let failure = NamespaceProduction::validate_binding(&bytes, substituted, identity, &memory)
            .unwrap_err();
        let DerivedError::StoredRow(source) = failure else {
            panic!("{failure:?}")
        };
        assert!(matches!(
            source.downcast_ref::<ProductionBindingError>(),
            Some(ProductionBindingError::Namespace { field: "recipe", expected, actual: found })
                if *expected == substituted && *found == actual
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_foreign_row_owner_is_refused_before_producing_attestation_membership() {
        let mut production = production(0);
        production.recipe.bounds = serde_json::from_value(serde_json::json!({
            ResourceBound::DeclaredStructureSize.name(): "1024",
        }))
        .unwrap();
        production.namespace = production.recipe.namespace().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let identity = production.identity_in(&memory).unwrap();
        let bytes = encode_record(&production).unwrap();
        let foreign = NamespaceId::new(InputIdentity::of_content(b"foreign row owner"));
        assert_ne!(foreign, production.namespace);
        let failure =
            NamespaceProduction::validate_binding(&bytes, foreign, identity, &memory).unwrap_err();
        let DerivedError::StoredRow(source) = failure else {
            panic!("{failure:?}");
        };
        assert!(matches!(source.downcast_ref::<ProductionBindingError>(),
            Some(ProductionBindingError::Namespace { field: "namespace", expected, actual })
                if *expected == foreign && *actual == production.namespace));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
