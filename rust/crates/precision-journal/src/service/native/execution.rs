use std::ops::ControlFlow;

use precision_pass_host::{
    Pass, PassBudget, PassContext, PassHost, PassIdentity, PassStop, PassTrigger,
};
use precision_resource_bounds::{ResourceBounds, ScopedMemory};
use precision_static_analysis::{
    NativeQualificationError, QualificationRequest, RECURSIVE_ANALYSIS_PASS_NAME,
    RecursiveAnalysis, qualify_native_with_budget,
};
use precision_store::Store;

use super::native_execution_pass::NativeExecutionPass;
use super::resource_declarations::producer_declarations;
use super::static_cache_pass::StaticCachePass;
use super::{
    AcceptedNativeAnalysis, NativeAnalysisInput, NativeExecutionRequest, NativePreparationError,
    NativeRunError, PreparedAnalysis,
};
use crate::Journal;

impl<S: Store> Journal<S> {
    /// Runs the fixed native analysis, cache and qualification path under the original host.
    ///
    /// The callback can project the admitted report while it remains under the pass budget.
    ///
    /// # Errors
    ///
    /// Original host, execution, cache, source, resource or projection refusal.
    pub fn run_native_analysis_with<'a, T, E>(
        &self,
        host: &PassHost,
        context: &PassContext,
        bounds: &ResourceBounds,
        request: NativeExecutionRequest<'a>,
        project: impl FnOnce(&PreparedAnalysis, &mut PassBudget<'_>) -> Result<ControlFlow<(), T>, E>,
    ) -> Result<ControlFlow<(), (AcceptedNativeAnalysis<'a>, T)>, NativeRunError>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        let pass = NativeExecutionPass::builder()
            .identity(PassIdentity::built_in(RECURSIVE_ANALYSIS_PASS_NAME)?)
            .build();
        let report =
            host.run_with_context(&pass, PassTrigger::Requested, context, |enclosing| {
                let declarations = producer_declarations(
                    request.loaded.declarations(),
                    request.providers.metadata,
                );
                let (producer, producer_context) = enclosing
                    .producer_scope(bounds, &declarations)
                    .map_err(PassStop::from)?;
                let mut budget = PassBudget::new(&producer_context);
                if checked(budget.checkpoint().map(ControlFlow::Continue))?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let preparation =
                    self.prepare_native_analysis(request, pass.identity(), &mut budget);
                let ControlFlow::Continue((prepared, input)) = checked(preparation)? else {
                    return Ok(ControlFlow::Break(()));
                };
                let projection = project(&prepared, &mut budget).map_err(PassStop::failed);
                let ControlFlow::Continue(projected) = checked(projection)? else {
                    return Ok(ControlFlow::Break(()));
                };
                if checked(budget.checkpoint().map(ControlFlow::Continue))?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                producer.validate_publication()?;
                Ok(ControlFlow::Continue((
                    prepared, input, producer, projected,
                )))
            })?;
        Ok(report.map_continue(|report| {
            let (prepared, input, producer, projected) = report.into_output();
            (
                AcceptedNativeAnalysis {
                    prepared,
                    input,
                    capability: request.capability,
                    producer,
                    enclosing: context.clone(),
                },
                projected,
            )
        }))
    }

    fn prepare_native_analysis<'a>(
        &self,
        request: NativeExecutionRequest<'a>,
        identity: &PassIdentity,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), (PreparedAnalysis, NativeAnalysisInput<'a>)>, PassStop> {
        let memory = ScopedMemory::new(budget.context());
        let (input, facts) =
            self.native_analysis_input(request.snapshot, request.loaded, &memory, budget)?;
        let non_returning = input.no_return_functions()?;
        let recipe = request.capability.map(|capability| &capability.recipe);
        let pass = RecursiveAnalysis::builder()
            .identity(identity.clone())
            .decoder(request.providers.decoder)
            .maybe_msvc_metadata(request.providers.metadata)
            .image(input.loaded().image())
            .bytes(input.loaded().bytes())
            .additional_entries(request.additional_entries)
            .minimum_string_characters(request.minimum_string_characters)
            .no_return_functions(non_returning)
            .build();
        let preparation = StaticCachePass::builder()
            .analysis(pass)
            .journal(self)
            .snapshot(input.snapshot())
            .loaded(input.loaded())
            .decoder(request.providers.decoder)
            .maybe_metadata(request.providers.metadata)
            .maybe_artifact(request.providers.artifact)
            .additional_entries(request.additional_entries)
            .minimum_string_characters(request.minimum_string_characters)
            .maybe_recipe(recipe)
            .no_return_witness(input.return_witness())
            .build();
        budget
            .context()
            .resources()
            .require_declarations(&preparation.resource_declarations())?;
        let ControlFlow::Continue(mut prepared) = preparation.run_with_budget(budget)? else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(recipe) = recipe {
            let qualification = qualify_native_with_budget(
                QualificationRequest::builder()
                    .image(input.loaded().image())
                    .bytes(input.loaded().bytes())
                    .decoder(request.providers.decoder)
                    .additional_entries(request.additional_entries)
                    .no_return_functions(non_returning)
                    .build(),
                budget,
            )
            .map_err(|cause| match cause {
                NativeQualificationError::Pass(stop) => stop,
                other => PassStop::failed(NativePreparationError::from(other)),
            })?;
            let sources = super::namespace_preparation::NamespaceSources {
                snapshot: input.snapshot(),
                image: input.loaded().image(),
                report: prepared.report(),
            };
            let ControlFlow::Continue(namespace) = super::namespace_preparation::prepare_namespace(
                qualification,
                recipe,
                sources,
                &facts,
                &memory,
                budget,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            prepared.namespace = Some(namespace);
        }
        budget.checkpoint()?;
        Ok(ControlFlow::Continue((prepared, input)))
    }
}

/// The result of one hosted step, replaced by a neutral stop when a nested source already stopped.
pub(super) fn checked<T>(
    result: Result<ControlFlow<(), T>, PassStop>,
) -> Result<ControlFlow<(), T>, PassStop> {
    if crate::derived::projection_entry()
        .map_err(PassStop::failed)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    result
}
