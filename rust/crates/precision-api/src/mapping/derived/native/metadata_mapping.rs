use std::ops::ControlFlow;

use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use precision_pass_host::PassBudget;
use precision_resource_bounds::{ResourceAdmission, ResourceBounds};

use super::source_projection::SourceProjection;
use crate::mapping::pagination::resource_failure;

/// Direct projection of one scoped namespace metadata source.
pub(crate) struct NativeMetadataMapping;

impl NativeMetadataMapping {
    pub(crate) fn fit(
        fitter: crate::mapping::pagination::PageFitter,
        items: Vec<wire::NativeNamespaceSummary>,
        identities: Vec<String>,
        revision: precision_journal::AnalysisRevision,
        binding: precision_binary_model::InputIdentity,
        source: precision_journal::NamespaceSource,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::ListNativeNamespacesResponse, ConnectError> {
        let mut measurement = super::metadata_measurement::MetadataMeasurement(fitter.encoding);
        fitter.fit_projected_with_measurement(
            items,
            identities,
            &(binding, source),
            |kept, refusals, token| {
                super::NativeListingMapping::namespaces_response(
                    revision, source, kept, refusals, token,
                )
            },
            budget,
            &mut measurement,
        )
    }

    pub(crate) fn encode(
        response: &wire::ListNativeNamespacesResponse,
        encoding: crate::mapping::response::ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<
        crate::mapping::response::EncodedResponse<wire::ListNativeNamespacesResponse>,
        ConnectError,
    > {
        super::metadata_encoding::encode(response, encoding, budget)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one projection of a namespace under one account, its sections visited in the order of the answer"
    )]
    pub(crate) fn project<A>(
        source: &precision_journal::NamespaceMetadataSource<'_, '_, '_, A>,
        bounds: &ResourceBounds,
        budget: &mut PassBudget<'_>,
        checkpoint: &dyn Fn() -> Result<(), precision_journal::JournalError>,
    ) -> Result<ControlFlow<(), wire::NativeNamespaceSummary>, ConnectError>
    where
        A: ResourceAdmission<Error: Into<precision_journal::DerivedError>> + ?Sized,
    {
        if SourceProjection::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeNamespaceSummary>(0)
            .map_err(resource_failure)?;
        budget
            .charge_storage::<String>(precision_binary_model::SHA256_HEX_CHARS)
            .map_err(resource_failure)?;
        let namespace_id = source.namespace().identity().to_string();
        let mut state = None;
        let control = source
            .visit_control(checkpoint, |context, value| {
                SourceProjection::object_in(context, value, &mut |field, node| {
                    let ControlFlow::Continue(is_state) = field
                        .try_equals_in("state", context)
                        .map_err(SourceProjection::projection_failure)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    if is_state {
                        let ControlFlow::Continue(projected) =
                            SourceProjection::state(context, node, budget, &mut |limit| {
                                source
                                    .retention_hold(limit, bounds, checkpoint)
                                    .map_err(journal_failure)
                            })?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        state = Some(projected);
                    }
                    Ok(ControlFlow::Continue(()))
                })
            })
            .map_err(journal_failure)?;
        let ControlFlow::Continue(control) = control else {
            return Ok(ControlFlow::Break(()));
        };
        control?;
        let ControlFlow::Continue(confirmed) = source
            .confirmed_content_digest(checkpoint)
            .map_err(journal_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let confirmed_content_digest = match confirmed {
            Some(digest) => {
                budget
                    .charge_storage::<String>(precision_binary_model::SHA256_HEX_CHARS)
                    .map_err(resource_failure)?;
                Some(digest.to_string())
            }
            None => None,
        };
        let mut production = None;
        let visited = source
            .visit_production(checkpoint, |context, value| {
                let ControlFlow::Continue(projected) =
                    SourceProjection::production(context, value, bounds, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                production = Some(projected);
                Ok::<_, ConnectError>(ControlFlow::Continue(()))
            })
            .map_err(journal_failure)?;
        let ControlFlow::Continue(visited) = visited else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(result) = visited {
            result?;
        }
        if let Some(production) = &mut production {
            let mut resources = None;
            let attestation = source
                .visit_attestation(checkpoint, |context, value| {
                    budget
                        .charge_storage::<wire::NativeRunAttestation>(0)
                        .map_err(resource_failure)?;
                    SourceProjection::root_in(context, value, &mut |node| {
                        let ControlFlow::Continue(bounds) =
                            SourceProjection::resource_limits_in(context, node, budget)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        resources = Some(wire::NativeRunAttestation {
                            bounds,
                            ..Default::default()
                        });
                        Ok(ControlFlow::Continue(()))
                    })
                })
                .map_err(journal_failure)?;
            let ControlFlow::Continue(attestation) = attestation else {
                return Ok(ControlFlow::Break(()));
            };
            if let Some(result) = attestation {
                result?;
            }
            production.producing_resources = resources.into();
        }
        let availability = match production {
            Some(production) => {
                wire::native_namespace_summary::Availability::Available(Box::new(production))
            }
            None => wire::native_namespace_summary::Availability::Unavailable(true),
        };
        Ok(ControlFlow::Continue(wire::NativeNamespaceSummary {
            namespace_id,
            state: state.ok_or_else(SourceProjection::invalid)?.into(),
            confirmed_content_digest,
            availability: Some(availability),
            ..Default::default()
        }))
    }
}

fn journal_failure(cause: precision_journal::JournalError) -> ConnectError {
    crate::ErrorCodes::of(precision_operations::OperationError::from(cause))
}
