use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use crate::traversal::root_scope::{RootScope, record_located};
use crate::{ModelProjectionError, ScratchGrant, ScratchRefusal, SourceContext};

use super::model_operation_preparation::ModelOperationPreparation;
use super::model_protocol_producer::ModelProducerState;

/// Direct source model entrance.
#[derive(Debug)]
pub struct DirectModelSource;
/// Staged source model entrance.
#[derive(Debug)]
pub struct StagedModelSource;
/// Acquired source model entrance.
#[derive(Debug)]
pub struct AcquiredModelSource;
/// Buffered source model entrance.
#[derive(Debug)]
pub struct BufferedModelSource;

/// Original-context custody for one model preparation handoff.
///
/// ```compile_fail,E0308
/// use precision_wire_model::{
///     SourceContext, SourceNode, prepare_model_source, project_model_source,
/// };
/// use std::ops::ControlFlow;
/// fn different_model() {
///     let context = SourceContext::refusing();
///     let Ok(ControlFlow::Continue(bootstrap)) = prepare_model_source::<u8>(&context) else {
///         return;
///     };
///     let _ = project_model_source::<u16>(
///         bootstrap, SourceNode::Number("7"), &mut |_| ControlFlow::Continue(()),
///     );
/// }
/// ```
pub struct ModelProjectionBootstrap<'context, 'account, Source, Domain, Mode, Model> {
    context: &'context SourceContext<'account>,
    grant: ScratchGrant<'account>,
    scope: RootScope,
    local: bool,
    marker: PhantomData<fn(Source, Domain, Mode, Model)>,
}

impl<Source, Domain, Mode, Model> std::fmt::Debug
    for ModelProjectionBootstrap<'_, '_, Source, Domain, Mode, Model>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelProjectionBootstrap")
            .finish_non_exhaustive()
    }
}

impl<'context, 'account, Source, Domain: Error + 'static, Mode, Model>
    ModelProjectionBootstrap<'context, 'account, Source, Domain, Mode, Model>
{
    pub(super) fn factory_bytes() -> Result<u64, crate::ProjectionError> {
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<&SourceContext<'account>>(),
                    size_of::<Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>>(),
                    size_of::<Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>>(),
                    size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
                    size_of::<Result<ScratchGrant<'account>, crate::traversal::root_scope::Located>>(
                    ),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<Self>(),
                    size_of::<Self>(),
                    size_of::<Result<u64, crate::ProjectionError>>(),
                    size_of::<Result<Option<ControlFlow<()>>, crate::ProjectionError>>(),
                    size_of::<u64>(),
                    size_of::<bool>(),
                ],
            )
        }
    }

    pub(super) fn new<'producer, 'consumer: 'producer, 'visitor: 'consumer, Producer, Constructor>(
        context: &'context SourceContext<'account>,
        constructor: Constructor,
    ) -> Result<ControlFlow<(), Self>, ModelProjectionError<Domain>>
    where
        'account: 'producer,
        Source: 'producer,
        Constructor: FnOnce(
            ModelProducerState<'producer, 'account, 'consumer, 'visitor, Source, Domain>,
        ) -> Producer,
    {
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        let local = match context.local_source_checkpoint().map_err(record_located)? {
            Some(ControlFlow::Continue(())) => true,
            Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            None => false,
        };
        let wrapper = const {
            crate::checked_workspace_size(
                0,
                &[size_of::<Self>(), size_of::<Self>(), size_of::<Source>()],
            )
        }
        .map_err(record_located)?;
        let bytes = if local {
            wrapper
        } else {
            ModelOperationPreparation::factory_bytes(constructor)
                .and_then(|preparation| {
                    preparation
                        .checked_add(wrapper)
                        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
                })
                .map_err(record_located)?
        };
        let grant = context
            .reserve(1, bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            context,
            grant: grant?,
            scope,
            local,
            marker: PhantomData,
        }))
    }

    pub(super) fn context(&self) -> &'context SourceContext<'account> {
        self.context
    }

    pub(super) fn uses_local_scope(&self) -> bool {
        self.local
    }

    pub(super) fn finish(self) -> Result<ControlFlow<()>, ModelProjectionError<Domain>> {
        let Self { grant, scope, .. } = self;
        drop(grant);
        let outcome = crate::traversal::projection_checkpoint_located().map_err(Into::into);
        drop(scope);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ModelProjectionError, SourceContext, SourceModel, SourceNode};

    use super::super::model_operation_preparation::ModelOperationPreparation;
    use super::super::model_protocol_producer;
    use super::{DirectModelSource, ModelProjectionBootstrap};

    #[test]
    fn direct_bootstrap_uses_the_original_account_and_releases_its_owner() {
        type Error = <u8 as SourceModel>::Error;
        type Bootstrap<'context, 'account, 'source> = ModelProjectionBootstrap<
            'context,
            'account,
            SourceNode<'source>,
            Error,
            DirectModelSource,
            u8,
        >;
        const SIBLING: u64 = 1;
        let caller = Bootstrap::factory_bytes().unwrap();
        let preparation = ModelOperationPreparation::factory_bytes(
            model_protocol_producer::producer::<SourceNode<'_>, Error>,
        )
        .unwrap();
        let owner = crate::checked_workspace_size(
            preparation,
            &[
                size_of::<Bootstrap<'_, '_, '_>>(),
                size_of::<Bootstrap<'_, '_, '_>>(),
                size_of::<SourceNode<'_>>(),
            ],
        )
        .unwrap();
        for limit in [SIBLING + caller + owner - 1, SIBLING + caller + owner] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, SIBLING).unwrap();
            let factory = context.reserve(1, caller).unwrap();
            let outcome = super::super::prepare_model_source::<u8>(&context);
            if limit == SIBLING + caller + owner {
                let Ok(ControlFlow::Continue(bootstrap)) = outcome else {
                    panic!("exact bootstrap admission refused");
                };
                drop(factory);
                assert_eq!(account.retained(), SIBLING + owner);
                drop(bootstrap);
            } else {
                assert!(matches!(outcome, Err(ModelProjectionError::Scratch(_))));
                drop(factory);
            }
            assert_eq!(account.retained(), SIBLING);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn unsupported_direct_capability_precedes_bootstrap_refusal() {
        let account = LimitedScratchAccount::new(0);
        let context = SourceContext::charged(&account);
        let sizing = super::super::model_source_factory_bytes::<crate::Buffered<u8>>();
        assert!(matches!(
            sizing,
            Err(ModelProjectionError::Acquisition {
                source: crate::BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::UnacquiredNode
                ),
            })
        ));
        let outcome = super::super::prepare_model_source::<crate::Buffered<u8>>(&context);
        assert!(matches!(
            outcome,
            Err(ModelProjectionError::Acquisition {
                source: crate::BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::UnacquiredNode
                ),
            })
        ));
        assert_eq!(account.retained(), 0);
    }
}
