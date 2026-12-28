use crate::tables::{last_sequence, read_entities, read_manifest};
use crate::{ArbitrationSnapshot, JournalError};
use precision_clock::Clock;
use precision_resource_bounds::ResourceBounds;
use precision_store::StoreRead;
use std::ops::ControlFlow;
use std::sync::Arc;

use super::analysis_summary::AnalysisSummary;
use crate::derived::view_identity as identity;

/// Current arbitration inputs from exactly the supplied store transaction.
#[cfg(feature = "test-support")]
pub(super) fn read_arbitration_snapshot(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    clock: Arc<dyn Clock>,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), ArbitrationSnapshot>, JournalError> {
    let manifest = read_manifest(reader, bounds, supported)?;
    let ControlFlow::Continue(read) = crate::derived::read_catalog_with_identity(
        reader,
        manifest.selected_analysis_set(),
        bounds,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(
        ArbitrationSnapshot::from_catalog_read(
            manifest,
            read_entities(reader, bounds)?,
            last_sequence(reader, bounds)?,
            read,
            *bounds,
            clock,
        )?,
    ))
}

/// Current arbitration inputs of a read-only snapshot.
///
/// The catalogue is the canonical view: headers, the claims of the selected namespaces and the reads of the
/// selected and current namespaces. Every other item is read through the reader the snapshot keeps.
pub(super) fn read_owned_arbitration_snapshot<R: StoreRead + Send + Sync + 'static>(
    reader: R,
    bounds: &ResourceBounds,
    clock: Arc<dyn Clock>,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), ArbitrationSnapshot>, JournalError> {
    let manifest = read_manifest(&reader, bounds, supported)?;
    let ControlFlow::Continue(catalog) = ({
        let plan = crate::derived::canonical_parts(&manifest, None, bounds);
        crate::derived::read_catalog_view(&reader, &plan, manifest.selected_analysis_set(), bounds)?
    }) else {
        return Ok(ControlFlow::Break(()));
    };
    crate::derived::admit_catalog(&catalog.catalog, bounds)?;
    let mut snapshot = ArbitrationSnapshot::from_catalog_read(
        manifest,
        read_entities(&reader, bounds)?,
        last_sequence(&reader, bounds)?,
        catalog,
        *bounds,
        clock,
    )?;
    snapshot.hold_reader(Box::new(reader));
    Ok(ControlFlow::Continue(snapshot))
}

pub(crate) fn revision_of(
    manifest: &precision_project_format::ProjectManifest,
    catalog: &crate::DerivedCatalog,
    sequence: crate::Sequence,
    bounds: &ResourceBounds,
) -> Result<crate::AnalysisRevision, crate::DerivedError> {
    revision_from_parts(
        manifest,
        catalog.incarnation,
        catalog.revision,
        sequence,
        &catalog.unverified,
        bounds,
    )
}

/// The analysis revision of the given stamp and manifest.
///
/// The view binds the selection and the canonical full verification outcome set.
/// Operation, limit and labelled figure changes invalidate tokens under identical durable revisions.
fn revision_from_parts(
    manifest: &precision_project_format::ProjectManifest,
    incarnation: precision_binary_model::InputIdentity,
    derived: crate::Sequence,
    sequence: crate::Sequence,
    outcomes: &std::collections::BTreeSet<crate::NamespaceUnverified>,
    bounds: &ResourceBounds,
) -> Result<crate::AnalysisRevision, crate::DerivedError> {
    let memory = precision_resource_bounds::ScopedMemory::new(bounds);
    let view = identity::view_identity(manifest.selected_analysis_set(), outcomes, &memory)?;
    Ok(crate::AnalysisRevision::builder()
        .canonical(sequence)
        .incarnation(incarnation)
        .derived(derived)
        .view(view)
        .build())
}

/// Current analysis revision with fresh verification outcomes from the same transaction.
pub(super) fn current_revision(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), crate::AnalysisRevision>, JournalError> {
    Ok(current_analysis_summary(reader, bounds, supported)?
        .map_continue(|summary| summary.revision))
}

/// Revision and counts from the same checked manifest and catalogue root.
pub(super) fn current_analysis_summary(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), AnalysisSummary>, JournalError> {
    Ok(current_summary_and_metadata(reader, bounds, supported)?
        .map_continue(|(summary, _)| summary))
}

/// Binds the page to the same completed catalogue view as the standalone summary.
pub(super) fn current_summary_and_metadata(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &precision_project_format::FormatVersion,
) -> Result<ControlFlow<(), (AnalysisSummary, Option<crate::derived::SoleMetadata>)>, JournalError>
{
    let manifest = read_manifest(reader, bounds, supported)?;
    let ControlFlow::Continue((root, view, sole)) =
        crate::derived::read_catalog_identity(reader, manifest.selected_analysis_set(), bounds)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let revision = crate::AnalysisRevision::builder()
        .canonical(last_sequence(reader, bounds)?)
        .incarnation(root.incarnation)
        .derived(root.revision)
        .view(view)
        .build();
    let summary = AnalysisSummary {
        revision,
        selected: manifest.selected_analysis().len(),
        namespace_count: root.namespace_count,
        cumulative_bytes: root.cumulative_bytes,
    };
    Ok(ControlFlow::Continue((summary, sole)))
}

#[cfg(test)]
mod tests {
    use crate::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use std::collections::BTreeSet;

    fn revision(outcomes: &BTreeSet<NamespaceUnverified>) -> crate::AnalysisRevision {
        super::revision_from_parts(
            &precision_project_format::ProjectManifest::builder().build(),
            InputIdentity::of_content(b"incarnation"),
            crate::Sequence::new(1),
            crate::Sequence::new(2),
            outcomes,
            &precision_resource_bounds::ResourceBounds::default(),
        )
        .unwrap()
    }

    #[test]
    fn every_outcome_field_and_row_validation_participates_in_the_view() {
        let original = NamespaceUnverified {
            namespace: NamespaceId::new(InputIdentity::of_content(b"held")),
            operation: UnverifiedOperation::HeaderValidation,
            limit: 100,
            figure: UnverifiedFigure::LowerBound(200),
        };
        let first = revision(&BTreeSet::from([original]));
        for changed in [
            NamespaceUnverified {
                operation: UnverifiedOperation::AttestationRow,
                ..original
            },
            NamespaceUnverified {
                operation: UnverifiedOperation::RowValidation,
                ..original
            },
            NamespaceUnverified {
                limit: 101,
                ..original
            },
            NamespaceUnverified {
                figure: UnverifiedFigure::Exact(200),
                ..original
            },
            NamespaceUnverified {
                figure: UnverifiedFigure::LowerBound(201),
                ..original
            },
            NamespaceUnverified {
                namespace: NamespaceId::new(InputIdentity::of_content(b"other")),
                ..original
            },
        ] {
            assert_ne!(
                revision(&BTreeSet::from([changed])).view,
                first.view,
                "{changed:?}"
            );
        }
        let row = NamespaceUnverified {
            operation: UnverifiedOperation::RowValidation,
            ..original
        };
        assert_ne!(
            revision(&BTreeSet::from([row])).view,
            revision(&BTreeSet::new()).view
        );
    }

    #[test]
    fn outcome_order_and_duplicate_observations_do_not_change_the_view() {
        let first = NamespaceUnverified {
            namespace: NamespaceId::new(InputIdentity::of_content(b"first")),
            operation: UnverifiedOperation::AttestationRow,
            limit: 100,
            figure: UnverifiedFigure::Exact(200),
        };
        let second = NamespaceUnverified {
            operation: UnverifiedOperation::RowValidation,
            ..first
        };
        assert_eq!(
            revision(&BTreeSet::from([first, second])),
            revision(&BTreeSet::from([second, first, second]))
        );
    }

    #[test]
    fn revision_identity_matches_the_owned_oracle_without_heap_allocation() {
        let selected = precision_claims::SelectedAnalysis::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"selected")))
            .request(
                precision_claims::AnalysisRequest::builder()
                    .input(InputIdentity::of_content(b"input"))
                    .producer(
                        precision_claims::Producer::builder()
                            .name(precision_claims::ProducerName::new("identity").unwrap())
                            .version(precision_claims::ProducerVersion::new("fixture").unwrap())
                            .build(),
                    )
                    .additional_entries(vec![precision_binary_model::VirtualAddress::new(u64::MAX)])
                    .minimum_string_characters(4)
                    .build(),
            )
            .selected_by(
                precision_attribution::TrackingLevel::Complete.project(
                    &precision_attribution::AttributionRecord::builder()
                        .client(precision_attribution::ClientName::new("identity\"client").unwrap())
                        .author(precision_attribution::AuthorName::new("auteur é\\𝄞").unwrap())
                        .build(),
                ),
            )
            .build();
        let manifests = [
            precision_project_format::ProjectManifest::builder().build(),
            precision_project_format::ProjectManifest::builder()
                .build()
                .with_selected_analysis(
                    precision_claims::SelectedAnalysisSet::new(vec![selected]).unwrap(),
                ),
        ];
        for manifest in manifests {
            for count in [0, 1, 1024] {
                let outcomes: BTreeSet<_> = (0..count)
                    .map(|index: u64| NamespaceUnverified {
                        namespace: NamespaceId::new(InputIdentity::of_content(
                            &index.to_le_bytes(),
                        )),
                        operation: match index % 3 {
                            0 => UnverifiedOperation::HeaderValidation,
                            1 => UnverifiedOperation::AttestationRow,
                            _ => UnverifiedOperation::RowValidation,
                        },
                        limit: 100 + index,
                        figure: if index.is_multiple_of(2) {
                            UnverifiedFigure::Exact(200 + index)
                        } else {
                            UnverifiedFigure::LowerBound(200 + index)
                        },
                    })
                    .collect();
                let encoded = if outcomes.is_empty() {
                    precision_project_format::encode_identity(manifest.selected_analysis()).unwrap()
                } else {
                    precision_project_format::encode_identity(&(
                        manifest.selected_analysis(),
                        &outcomes,
                    ))
                    .unwrap()
                };
                let scoped = if outcomes.is_empty() {
                    precision_project_format::encode_scoped(
                        manifest.selected_analysis_set(),
                        precision_project_format::EmissionMode::Identity,
                    )
                    .unwrap()
                } else {
                    super::identity::encoded_selection_outcomes(
                        manifest.selected_analysis_set(),
                        &outcomes,
                    )
                };
                assert_eq!(scoped, encoded);
                let measured = allocation_counter::measure(|| {
                    let actual = super::revision_from_parts(
                        &manifest,
                        InputIdentity::of_content(b"incarnation"),
                        crate::Sequence::new(1),
                        crate::Sequence::new(2),
                        &outcomes,
                        &precision_resource_bounds::ResourceBounds::default(),
                    )
                    .unwrap();
                    assert_eq!(actual.view, InputIdentity::of_content(&encoded));
                });
                assert_eq!(measured.count_total, 0, "outcomes={count}, {measured:?}");
            }
        }
    }
}
