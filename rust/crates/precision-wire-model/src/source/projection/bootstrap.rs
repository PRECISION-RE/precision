use std::{marker::PhantomData, ops::ControlFlow};

use crate::traversal::root_scope::{RootScope, record_fault};
use crate::{ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, SourceValue};

/// Original-account bootstrap for one scoped source projection.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct SourceProjectionBootstrap<'context, 'account, S: SourceValue + ?Sized> {
    context: &'context SourceContext<'account>,
    #[builder(name = grant)]
    _grant: ScratchGrant<'account>,
    #[builder(name = scope)]
    _scope: RootScope,
    #[builder(skip = PhantomData)]
    marker: PhantomData<fn(&S)>,
}

impl<S: SourceValue + ?Sized> std::fmt::Debug for SourceProjectionBootstrap<'_, '_, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SourceProjectionBootstrap")
            .finish_non_exhaustive()
    }
}

impl<'context, 'account, S: SourceValue + ?Sized> SourceProjectionBootstrap<'context, 'account, S> {
    /// Bytes a governed caller retains for the factory attempt and its result handoff.
    ///
    /// # Errors
    /// The exact footprint cannot be represented by the account.
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub fn factory_bytes() -> Result<u64, ProjectionError> {
        const {
            let sized = 'sizing: {
                macro_rules! pair {
                    ($first:ty, $second:ty) => {
                        match size_of::<$first>().checked_add(size_of::<$second>()) {
                            Some(bytes) => bytes,
                            None => break 'sizing None,
                        }
                    };
                }
                let first = pair!(
                    SourceProjectionBootstrapBuilder<'context, 'account, S>,
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetContext,
                    >
                );
                let second = pair!(
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetContext,
                    >,
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetGrant<
                            source_projection_bootstrap_builder::SetContext,
                        >,
                    >
                );
                let third = pair!(
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetGrant<
                            source_projection_bootstrap_builder::SetContext,
                        >,
                    >,
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetScope<
                            source_projection_bootstrap_builder::SetGrant<
                                source_projection_bootstrap_builder::SetContext,
                            >,
                        >,
                    >
                );
                let last = pair!(
                    SourceProjectionBootstrapBuilder<
                        'context,
                        'account,
                        S,
                        source_projection_bootstrap_builder::SetScope<
                            source_projection_bootstrap_builder::SetGrant<
                                source_projection_bootstrap_builder::SetContext,
                            >,
                        >,
                    >,
                    Self
                );
                let mut bytes = if first > second { first } else { second };
                if third > bytes {
                    bytes = third;
                }
                if last > bytes {
                    bytes = last;
                }
                macro_rules! add_size {
                    ($component:ty) => {
                        match bytes.checked_add(size_of::<$component>()) {
                            Some(total) => bytes = total,
                            None => break 'sizing None,
                        }
                    };
                }
                add_size!(Result<ControlFlow<(), Self>, ProjectionError>);
                add_size!(Result<ControlFlow<(), Self>, ProjectionError>);
                add_size!(Result<ScratchGrant<'account>, ScratchRefusal>);
                add_size!(Result<ScratchGrant<'account>, ProjectionError>);
                add_size!(ScratchGrant<'account>);
                add_size!(Result<u64, ProjectionError>);
                add_size!(&SourceContext<'account>);
                add_size!(u64);
                if (bytes as u128) > (u64::MAX as u128) {
                    break 'sizing None;
                }
                Some(bytes as u64)
            };
            match sized {
                Some(bytes) => Ok(bytes),
                None => Err(ProjectionError::WorkspaceSizeOverflow),
            }
        }
    }

    /// Reserves this projection's exact bootstrap on the borrowed original account.
    ///
    /// # Errors
    /// Original account refusal, pending projection failure or unrepresentable footprint.
    pub fn new(
        context: &'context SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, ProjectionError> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        let preparation = super::super::root_projection_preparation::bootstrap_bytes(
            super::producer::produce::<S>,
        )
        .map_err(record_fault)?;
        let bytes = super::super::workspace_size::checked_workspace_size(
            preparation,
            &[size_of::<Self>(), size_of::<Self>()],
        )
        .map_err(record_fault)?;
        let grant = context
            .reserve(1, bytes)
            .map_err(|source| record_fault(source.into()));
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let bootstrap = Self::builder()
            .context(context)
            .grant(grant?)
            .scope(scope)
            .build();
        Ok(ControlFlow::Continue(bootstrap))
    }

    pub(super) fn context(&self) -> &'context SourceContext<'account> {
        self.context
    }
}
