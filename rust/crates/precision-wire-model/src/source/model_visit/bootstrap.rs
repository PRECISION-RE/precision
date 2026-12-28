use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{
    ModelProjectionError, ModelVisitError, ScratchGrant, ScratchRefusal, SourceContext, SourceModel,
};

/// Checked direct model visit.
#[derive(Debug)]
pub struct DirectModelVisit;
/// Checked acquired model visit.
#[derive(Debug)]
pub struct AcquiredModelVisit;
/// Checked replayable model visit.
#[derive(Debug)]
pub struct ValueModelVisit;

/// Original-context custody for one checked model-visit handoff.
///
/// ```compile_fail,E0308
/// use precision_wire_model::{
///     SourceContext, SourceNode, prepare_direct_model_visit, try_project_model_source,
/// };
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn different_model() {
///     let context = SourceContext::refusing();
///     let Ok(ControlFlow::Continue(bootstrap)) =
///         prepare_direct_model_visit::<u8, Infallible>(&context) else { return };
///     let _ = try_project_model_source::<u16, Infallible>(
///         bootstrap, SourceNode::Number("7"), &mut |_| Ok(ControlFlow::Continue(())),
///     );
/// }
/// ```
///
/// ```compile_fail,E0308
/// use precision_wire_model::{
///     BufferedSource, SourceContext, prepare_direct_model_visit,
///     try_project_model_acquired_source,
/// };
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn different_mode(source: BufferedSource<'_>) {
///     let context = SourceContext::refusing();
///     let Ok(ControlFlow::Continue(bootstrap)) =
///         prepare_direct_model_visit::<u8, Infallible>(&context) else { return };
///     let _ = try_project_model_acquired_source::<u8, Infallible>(
///         bootstrap, source, &mut |_| Ok(ControlFlow::Continue(())),
///     );
/// }
/// ```
pub struct ModelVisitBootstrap<
    'context,
    'account,
    Model: SourceModel,
    Visitor: Error + 'static,
    State,
    Mode,
> {
    core: VisitBootstrapCore<'context, 'account>,
    marker: PhantomData<fn(Model, Visitor, State, Mode)>,
}

impl<Model: SourceModel, Visitor: Error + 'static, State, Mode> std::fmt::Debug
    for ModelVisitBootstrap<'_, '_, Model, Visitor, State, Mode>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelVisitBootstrap")
            .finish_non_exhaustive()
    }
}

impl<'context, 'account, Model: SourceModel, Visitor: Error + 'static, State, Mode>
    ModelVisitBootstrap<'context, 'account, Model, Visitor, State, Mode>
{
    pub(super) fn factory_bytes() -> Result<u64, crate::ProjectionError> {
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<&SourceContext<'account>>(),
                    size_of::<Result<ControlFlow<(), Self>, ModelVisitError<Model::Error, Visitor>>>(
                    ),
                    size_of::<Result<ControlFlow<(), Self>, ModelVisitError<Model::Error, Visitor>>>(
                    ),
                    size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
                    size_of::<Result<ScratchGrant<'account>, Located>>(),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<Self>(),
                    size_of::<Self>(),
                    size_of::<Result<u64, crate::ProjectionError>>(),
                    size_of::<u64>(),
                ],
            )
        }
    }

    pub(super) fn new(
        context: &'context SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, ModelVisitError<Model::Error, Visitor>> {
        if crate::traversal::projection_checkpoint_located()
            .map_err(ModelProjectionError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        // The caller holds factory attempts and their results through receipt.
        // The bootstrap carries the same core into the visit.
        let bytes = const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<VisitBootstrapCore<'context, 'account>>(),
                    size_of::<State>(),
                ],
            )
        }
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?;
        let grant = context
            .reserve(1, bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()
            .map_err(ModelProjectionError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let core = VisitBootstrapCore {
            context,
            grant: grant.map_err(ModelProjectionError::from)?,
            scope,
        };
        Ok(ControlFlow::Continue(Self {
            core,
            marker: PhantomData,
        }))
    }

    pub(super) fn into_core(self) -> VisitBootstrapCore<'context, 'account> {
        self.core
    }
}

pub(super) struct VisitBootstrapCore<'context, 'account> {
    pub(super) context: &'context SourceContext<'account>,
    grant: ScratchGrant<'account>,
    scope: RootScope,
}

impl VisitBootstrapCore<'_, '_> {
    pub(super) fn finish(self) -> Result<ControlFlow<()>, Located> {
        let Self { grant, scope, .. } = self;
        drop(grant);
        let outcome = crate::traversal::projection_checkpoint_located();
        drop(scope);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use std::{convert::Infallible, ops::ControlFlow};

    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ModelProjectionError, ModelVisitError, SourceContext, SourceNode};

    use super::{DirectModelVisit, ModelVisitBootstrap};

    #[test]
    fn visit_bootstrap_transfers_one_admitted_core() {
        type Bootstrap<'context, 'account, 'source> = ModelVisitBootstrap<
            'context,
            'account,
            u8,
            Infallible,
            SourceNode<'source>,
            DirectModelVisit,
        >;
        const SIBLING: u64 = 1;
        let factory_bytes = Bootstrap::factory_bytes().unwrap();
        let core_bytes =
            (size_of::<super::VisitBootstrapCore<'_, '_>>() + size_of::<SourceNode<'_>>()) as u64;
        let account = LimitedScratchAccount::new(SIBLING + factory_bytes + core_bytes);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, SIBLING).unwrap();
        let factory = context.reserve(1, factory_bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            super::super::prepare_direct_model_visit::<u8, Infallible>(&context).unwrap()
        else {
            panic!("visit bootstrap stopped");
        };
        drop(factory);
        let core = bootstrap.into_core();
        assert_eq!(account.retained(), SIBLING + core_bytes);
        assert!(matches!(core.finish(), Ok(ControlFlow::Continue(()))));
        assert_eq!(account.retained(), SIBLING);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn visit_bootstrap_refusal_preserves_the_original_sibling() {
        type Bootstrap<'context, 'account, 'source> = ModelVisitBootstrap<
            'context,
            'account,
            u8,
            Infallible,
            SourceNode<'source>,
            DirectModelVisit,
        >;
        const SIBLING: u64 = 1;
        let caller = Bootstrap::factory_bytes().unwrap();
        let account = LimitedScratchAccount::new(SIBLING + caller);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, SIBLING).unwrap();
        let factory = context.reserve(1, caller).unwrap();
        let outcome = super::super::prepare_direct_model_visit::<u8, Infallible>(&context);
        assert!(matches!(
            outcome,
            Err(ModelVisitError::Model(ModelProjectionError::Scratch(_)))
        ));
        drop(factory);
        assert_eq!(account.retained(), SIBLING);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn earlier_typed_stop_prevents_factory_admission() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};
        use std::cell::Cell;

        #[derive(Debug)]
        struct Account(Cell<usize>);
        impl ScratchAccount for Account {
            fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
                self.0.set(self.0.get() + 1);
                Err(ScratchRefusal)
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                panic!("no admission may release");
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let account = Account(Cell::new(0));
        let context = SourceContext::charged(&account);
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                super::super::prepare_direct_model_visit::<u8, Infallible>(&context),
                Ok(ControlFlow::Break(()))
            ));
            assert_eq!(account.0.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
