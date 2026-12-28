use super::NativeAnalysisMapping;
use super::recompute_projection::NativeRecomputeProjection;
use crate::mapping::response::EncodedResponse;
use crate::response::RecomputeDiagnostic;
use precision_attribution::TrackedAttribution;
use precision_contract::precision::analysis::v1::RecomputeSelectedAnalysisResponse;
use precision_operations::RequestScope;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::cell::RefCell;
use std::ops::ControlFlow;
use std::sync::Arc;

impl NativeAnalysisMapping {
    pub(crate) fn recomputed<S: Store, V: VersionControl>(
        scope: &RequestScope<S, V>,
        initiated_by: &TrackedAttribution,
        encoding: crate::mapping::response::ResponseEncoding,
        capacity: u64,
        client_capacity: Option<u64>,
        diagnostic: Option<&Arc<RecomputeDiagnostic>>,
    ) -> Result<
        ControlFlow<(), EncodedResponse<RecomputeSelectedAnalysisResponse>>,
        connectrpc::ConnectError,
    > {
        let operations = scope.operations();
        let reply = RefCell::new(
            NativeRecomputeProjection::builder()
                .initiated_by(initiated_by)
                .encoding(encoding)
                .capacity(capacity)
                .server_capacity(
                    operations
                        .bounds()
                        .limit(precision_resource_bounds::ResourceBound::ApiResponseSize),
                )
                .maybe_client_capacity(client_capacity)
                .build(),
        );
        let outcome = scope
            .recompute_selected_with(
                |budget| {
                    reply.borrow_mut().initialize(budget)?;
                    if let Some(diagnostic) = diagnostic {
                        diagnostic.mark_admitted();
                    }
                    Ok(())
                },
                |selected, observed, failure, progress, budget| {
                    reply
                        .borrow_mut()
                        .admit_item(selected, observed, failure, &progress, budget)
                },
                |prepared, progress, budget| {
                    let projected = reply.borrow_mut().project(
                        prepared,
                        operations.primary_decoder_name(),
                        &progress,
                        budget,
                    );
                    if precision_wire_model::projection_checkpoint()
                        .map_err(precision_journal::DerivedError::from)
                        .map_err(precision_journal::JournalError::from)?
                        .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    projected.map(ControlFlow::Continue)
                },
                |batch, budget, owner| {
                    reply
                        .borrow_mut()
                        .complete(batch, budget, owner, diagnostic)
                },
            )
            .map_err(|cause| RecomputeDiagnostic::map_operation(diagnostic, cause))?;
        match outcome {
            ControlFlow::Continue(reply) => reply.map(ControlFlow::Continue),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }
}
