use std::ops::ControlFlow;

use super::{ModelEntrance, ModelProjectionError, ModelVisitor, SourceModel};
use crate::{NodeVisitor, Projection, SourceContext, WireValue};

#[derive(Debug)]
struct PresentOption<'value>(&'value dyn WireValue);

impl WireValue for PresentOption<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.0.visit_root(visitor)
    }
}

fn visit_present_option(value: &dyn WireValue, visitor: &mut ModelVisitor<'_>) -> ControlFlow<()> {
    visitor(&PresentOption(value))
}

fn option_callback<'call, 'account: 'call, 'visitor: 'call>(
    (context, visitor): (
        &'call SourceContext<'account>,
        &'call mut ModelVisitor<'visitor>,
    ),
) -> impl FnMut(&dyn WireValue) -> ControlFlow<()> + 'call {
    move |value| {
        let bytes = const {
            crate::checked_workspace_size(
                0,
                &[size_of::<PresentOption<'_>>(), size_of::<ControlFlow<()>>()],
            )
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(source) => {
                crate::traversal::root_scope::record_located(source);
                return ControlFlow::Break(());
            }
        };
        let grant = context
            .reserve(1, bytes)
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
        if !matches!(
            crate::traversal::projection_checkpoint_located(),
            Ok(ControlFlow::Continue(()))
        ) {
            return ControlFlow::Break(());
        }
        let Ok(grant) = grant else {
            return ControlFlow::Break(());
        };
        let outcome = visit_present_option(value, visitor);
        drop(grant);
        match crate::traversal::projection_checkpoint_located() {
            Ok(ControlFlow::Continue(())) => outcome,
            Ok(ControlFlow::Break(())) | Err(_) => ControlFlow::Break(()),
        }
    }
}

fn callback_sizes<
    'call,
    'account: 'call,
    'visitor: 'call,
    Domain: std::error::Error + 'static,
    Input,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<(u64, u64), crate::ProjectionError>
where
    Constructor: FnOnce(
        (
            &'call SourceContext<'account>,
            &'call mut ModelVisitor<'visitor>,
        ),
    ) -> Callback,
{
    let resident = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<Result<crate::ScratchGrant<'account>, crate::ScratchRefusal>>(),
                size_of::<
                    Result<crate::ScratchGrant<'account>, crate::traversal::root_scope::Located>,
                >(),
                size_of::<crate::ScratchGrant<'account>>(),
                size_of::<Result<u64, crate::ProjectionError>>(),
                size_of::<crate::TypedFailureCapture>(),
                size_of::<Result<Projection, ModelProjectionError<Domain>>>(),
                size_of::<
                    Result<
                        Projection,
                        crate::TypedFailureBoundaryError<ModelProjectionError<Domain>>,
                    >,
                >(),
                size_of::<
                    Result<
                        ControlFlow<(), crate::ScratchGrant<'account>>,
                        crate::traversal::root_scope::Located,
                    >,
                >(),
                size_of::<
                    Result<
                        ControlFlow<(), crate::ScratchGrant<'account>>,
                        crate::traversal::root_scope::Located,
                    >,
                >(),
            ],
        )
    }?;
    let setup = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<(&SourceContext<'account>, &mut ModelVisitor<'visitor>)>(),
                size_of::<(&SourceContext<'account>, &mut ModelVisitor<'visitor>)>(),
                size_of::<fn((&SourceContext<'account>, &mut ModelVisitor<'visitor>)) -> Callback>(
                ),
                size_of::<Callback>(),
                size_of::<Input>(),
                size_of::<Input>(),
                size_of::<OptionOperation<Input, Domain>>(),
                size_of::<(
                    &SourceContext<'account>,
                    Input,
                    &mut ModelVisitor<'visitor>,
                    crate::ScratchGrant<'account>,
                    crate::ScratchGrant<'account>,
                    OptionOperation<Input, Domain>,
                )>(),
                size_of::<(
                    &SourceContext<'account>,
                    Input,
                    &mut ModelVisitor<'visitor>,
                    crate::ScratchGrant<'account>,
                    crate::ScratchGrant<'account>,
                    OptionOperation<Input, Domain>,
                )>(),
            ],
        )
    }?;
    Ok((resident, setup))
}

pub(super) fn project_option<T: SourceModel>(
    context: &SourceContext<'_>,
    entrance: ModelEntrance<'_, '_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    if matches!(&entrance, ModelEntrance::Direct(_)) && super::check_direct_model::<T>()?.is_break()
    {
        return Ok(Projection::Stopped);
    }
    project_option_with(context, entrance, visitor, model_operation::<T>)
}

pub(super) fn project_buffered_option<T: crate::BufferedSourceModel>(
    context: &SourceContext<'_>,
    source: crate::BufferedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_option_with(context, source, visitor, buffered_operation::<T>)
}

type OptionOperation<Input, Domain> =
    for<'account> fn(
        &SourceContext<'account>,
        &crate::TypedFailureCapture,
        Input,
        &mut ModelVisitor<'_>,
        Option<crate::ScratchGrant<'account>>,
    ) -> Result<Projection, ModelProjectionError<Domain>>;

fn model_operation<'account, T: SourceModel>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    entrance: ModelEntrance<'_, '_>,
    visitor: &mut ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    super::model_source_value::project_model_entrance::<T>(
        context, capture, entrance, visitor, setup,
    )
}

fn buffered_operation<'account, T: crate::BufferedSourceModel>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    source: crate::BufferedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    super::model_source_value::project_buffered_entrance::<T>(
        context, capture, source, visitor, setup,
    )
}

fn project_option_with<Domain: std::error::Error + 'static, Input>(
    context: &SourceContext<'_>,
    input: Input,
    visitor: &mut ModelVisitor<'_>,
    operation: OptionOperation<Input, Domain>,
) -> Result<Projection, ModelProjectionError<Domain>> {
    if crate::model_projection_checkpoint::<Domain>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let (resident_bytes, setup_bytes) = callback_sizes::<Domain, Input, _, _>(option_callback)
        .map_err(crate::traversal::root_scope::record_located)?;
    let resident = context
        .reserve(1, resident_bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if crate::model_projection_checkpoint::<Domain>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let resident = resident?;
    let setup = context
        .reserve(1, setup_bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if crate::model_projection_checkpoint::<Domain>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let setup = setup?;
    crate::with_typed_failure_state(
        (context, input, visitor, resident, setup, operation),
        run_option::<Domain, Input>,
    )
    .map_err(|error| match error {
        crate::TypedFailureBoundaryError::Operation(source) => source,
        crate::TypedFailureBoundaryError::Unreported => ModelProjectionError::Protocol {
            source: crate::ProjectionError::UnreportedTypedFailure,
        },
    })
}

fn run_option<'account, Domain: std::error::Error + 'static, Input>(
    capture: &crate::TypedFailureCapture,
    (context, input, visitor, resident, setup, operation): (
        &SourceContext<'account>,
        Input,
        &mut ModelVisitor<'_>,
        crate::ScratchGrant<'account>,
        crate::ScratchGrant<'account>,
        OptionOperation<Input, Domain>,
    ),
) -> Result<Projection, ModelProjectionError<Domain>> {
    let mut callback = option_callback((context, visitor));
    if crate::model_projection_checkpoint::<Domain>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let outcome = operation(context, capture, input, &mut callback, Some(setup));
    drop(callback);
    let outcome = match outcome {
        Err(source) if capture.owns_stop() => Err(source),
        Err(source) => match capture.capture_located() {
            Ok(true) => Err(source),
            Ok(false) => Ok(Projection::Stopped),
            Err(located) => Err(located.into()),
        },
        success => success,
    };
    drop(resident);
    match outcome {
        Ok(projected) if !capture.owns_stop() => {
            match crate::model_projection_checkpoint::<Domain>()? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::PresentOption;
    use crate::{Projection, project};

    #[test]
    fn present_option_forwards_the_child_root_and_stops_at_its_delivery() {
        let value = true;
        let mut deliveries = 0;
        let projected = project(&PresentOption(&value), &mut |_| {
            deliveries += 1;
            ControlFlow::Break(())
        });
        assert!(
            matches!(projected, Ok(Projection::Stopped)),
            "a present option stopped at its delivery projects as stopped, got {projected:?}"
        );
        assert_eq!(
            deliveries, 1,
            "a stopped present option delivers exactly once"
        );
    }
}
