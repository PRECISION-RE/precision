use std::{error::Error, ops::ControlFlow};

use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{ModelProjectionError, Projection, ScratchGrant, ScratchRefusal, SourceContext};

use super::ModelVisitor;
use super::model_protocol_producer::{ModelAction, ModelProducerState};

/// Caller-owned model invocation and return storage.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct ModelOperationPreparation<'account> {
    setup: Option<ScratchGrant<'account>>,
    frame: ScratchGrant<'account>,
    scope: RootScope,
}

impl<'account> ModelOperationPreparation<'account> {
    pub(super) fn factory_bytes<
        'context,
        'consumer,
        'visitor: 'consumer,
        Source,
        Domain,
        Producer,
        Constructor,
    >(
        _: Constructor,
    ) -> Result<u64, crate::ProjectionError>
    where
        'account: 'context,
        Domain: Error + 'static,
        Constructor: FnOnce(
            ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain>,
        ) -> Producer,
    {
        // TODO: Complete the factory refusal and return-handoff ownership census.
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<Constructor>(),
                    size_of::<&SourceContext<'account>>(),
                    size_of::<Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>>(),
                    size_of::<Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>>(),
                    size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
                    size_of::<Result<ScratchGrant<'account>, Located>>(),
                    size_of::<Result<u64, crate::ProjectionError>>(),
                    size_of::<u64>(),
                    size_of::<u64>(),
                    size_of::<u64>(),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<Result<u64, Located>>(),
                    size_of::<[usize; 2]>(),
                    size_of::<[usize; 3]>(),
                    size_of::<usize>(),
                    size_of::<usize>(),
                ],
            )
        }
    }

    pub(super) fn new<
        'context,
        'consumer,
        'visitor: 'consumer,
        Source,
        Domain,
        Producer,
        Constructor,
    >(
        context: &'context SourceContext<'account>,
        _: Constructor,
    ) -> Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>
    where
        Domain: Error + 'static,
        Constructor: FnOnce(
            ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain>,
        ) -> Producer,
    {
        type Reply<D> = Result<Projection, ModelProjectionError<D>>;
        type Failure<D> = Option<crate::SelectedFailure<ModelProjectionError<D>>>;
        type RootReply = Result<Result<Projection, std::convert::Infallible>, Located>;
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        let setup_bytes =
            Self::setup_bytes::<Source, Domain, Producer, Constructor>().map_err(record_located)?;
        let admission = size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>()
            .max(size_of::<Result<ScratchGrant<'account>, Located>>())
            .max(size_of::<Result<ControlFlow<(), Self>, Located>>());
        let walking = size_of::<std::cell::RefCell<Failure<Domain>>>() + size_of::<RootReply>();
        let selecting = size_of::<Failure<Domain>>()
            + size_of::<RootReply>()
            + size_of::<Result<Reply<Domain>, Located>>();
        let finishing = size_of::<Result<Reply<Domain>, Located>>()
            + size_of::<Reply<Domain>>().max(size_of::<
                Result<Projection, crate::TypedFailureBoundaryError<ModelProjectionError<Domain>>>,
            >());
        // The root's selected failure is moved out before the terminal reply
        // crosses the typed boundary.
        let frame_bytes = crate::checked_workspace_size(
            0,
            &[
                admission.max(walking).max(selecting).max(finishing),
                size_of::<crate::TypedFailureCapture>(),
                size_of::<Self>(),
            ],
        )
        .map_err(record_located)?;
        let frame = context
            .reserve(1, frame_bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame?;
        let setup = context
            .reserve(1, setup_bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let setup = setup?;
        let builder_bytes = Self::builder_bytes()?;
        let construction_bytes = crate::checked_workspace_size(
            builder_bytes,
            &[
                size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
                size_of::<Result<ScratchGrant<'account>, Located>>(),
                size_of::<ScratchGrant<'account>>(),
            ],
        )
        .map_err(record_located)?;
        let construction = context
            .reserve(1, construction_bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let construction = construction?;
        let preparation = Self::builder()
            .setup(setup)
            .frame(frame)
            .scope(scope)
            .build();
        drop(construction);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(preparation))
    }

    /// Bytes of the setup: what builds the producer state and what the walk is entered with.
    fn setup_bytes<
        'context,
        'consumer,
        'visitor: 'consumer,
        Source,
        Domain,
        Producer,
        Constructor,
    >() -> Result<u64, crate::ProjectionError>
    where
        'account: 'context,
        Domain: Error + 'static,
    {
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<Constructor>(),
                    size_of::<
                        ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain>,
                    >(),
                    size_of::<
                        ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain>,
                    >(),
                    size_of::<
                        fn(
                            ModelProducerState<
                                'context,
                                'account,
                                'consumer,
                                'visitor,
                                Source,
                                Domain,
                            >,
                        ) -> Producer,
                    >(),
                    size_of::<(
                        &SourceContext<'account>,
                        Self,
                        Source,
                        ModelAction<Source, Domain>,
                        &mut ModelVisitor<'visitor>,
                    )>(),
                    size_of::<(
                        &SourceContext<'account>,
                        Self,
                        Source,
                        ModelAction<Source, Domain>,
                        &mut ModelVisitor<'visitor>,
                    )>(),
                ],
            )
        }
    }

    /// Bytes of the largest pair of builder states that are live at once while the preparation is built.
    fn builder_bytes() -> Result<u64, Located> {
        let pair = |first, second| {
            crate::checked_workspace_size(0, &[first, second]).map_err(record_located)
        };
        let largest = pair(
            size_of::<ModelOperationPreparationBuilder<'account>>(),
            size_of::<
                ModelOperationPreparationBuilder<
                    'account,
                    model_operation_preparation_builder::SetSetup,
                >,
            >(),
        )?
        .max(pair(
            size_of::<
                ModelOperationPreparationBuilder<
                    'account,
                    model_operation_preparation_builder::SetSetup,
                >,
            >(),
            size_of::<
                ModelOperationPreparationBuilder<
                    'account,
                    model_operation_preparation_builder::SetFrame<
                        model_operation_preparation_builder::SetSetup,
                    >,
                >,
            >(),
        )?)
        .max(pair(
            size_of::<
                ModelOperationPreparationBuilder<
                    'account,
                    model_operation_preparation_builder::SetFrame<
                        model_operation_preparation_builder::SetSetup,
                    >,
                >,
            >(),
            size_of::<
                ModelOperationPreparationBuilder<
                    'account,
                    model_operation_preparation_builder::SetScope<
                        model_operation_preparation_builder::SetFrame<
                            model_operation_preparation_builder::SetSetup,
                        >,
                    >,
                >,
            >(),
        )?)
        .max(
            crate::checked_workspace_size(
                0,
                &[size_of::<
                    ModelOperationPreparationBuilder<
                        'account,
                        model_operation_preparation_builder::SetScope<
                            model_operation_preparation_builder::SetFrame<
                                model_operation_preparation_builder::SetSetup,
                            >,
                        >,
                    >,
                >()],
            )
            .map_err(record_located)?,
        );
        Ok(largest)
    }

    pub(super) fn take_setup(&mut self) -> Option<ScratchGrant<'account>> {
        self.setup.take()
    }

    pub(super) fn finish<Domain: Error + 'static>(
        self,
        outcome: Result<Result<Projection, ModelProjectionError<Domain>>, Located>,
    ) -> Result<Projection, ModelProjectionError<Domain>> {
        let Self {
            setup,
            frame,
            scope,
        } = self;
        drop(setup);
        drop(frame);
        let checkpoint = crate::traversal::projection_checkpoint_located();
        drop(scope);
        match outcome {
            Err(source) => Err(source.into()),
            Ok(Err(source)) => Err(source),
            Ok(Ok(projected)) => match checkpoint? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            },
        }
    }
}
