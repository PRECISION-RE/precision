use std::error::Error;

use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{ModelProjectionError, ModelVisitError, Projection};
use crate::{ScratchGrant, SourceContext};

/// Checked-call state retained until projection and caller chronology are resolved.
pub(super) struct ModelVisitFrame<'account, Visitor> {
    pub(super) failure: Option<Visitor>,
    pub(super) earlier_projection: Option<Located>,
    _grant: ScratchGrant<'account>,
    pub(super) typed_failure: crate::TypedFailureCapture,
    _scope: RootScope,
}

impl<'account, Visitor: Error + 'static> ModelVisitFrame<'account, Visitor> {
    pub(super) fn factory_bytes() -> Result<u64, crate::ProjectionError> {
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<Result<std::ops::ControlFlow<(), Self>, Located>>(),
                    size_of::<Result<std::ops::ControlFlow<(), Self>, Located>>(),
                    size_of::<Result<ScratchGrant<'account>, crate::ScratchRefusal>>(),
                    size_of::<Result<ScratchGrant<'account>, Located>>(),
                    size_of::<ScratchGrant<'account>>(),
                    size_of::<Result<u64, crate::ProjectionError>>(),
                    size_of::<u64>(),
                ],
            )
        }
    }

    pub(super) fn new<Domain: Error + 'static>(
        context: &SourceContext<'account>,
    ) -> Result<std::ops::ControlFlow<(), Self>, Located> {
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let bytes = const {
            let selecting_fault = size_of::<Result<Projection, ModelProjectionError<Domain>>>()
                + size_of::<Result<bool, Located>>();
            let checking_success =
                size_of::<Projection>() + size_of::<Result<std::ops::ControlFlow<()>, Located>>();
            let returned = size_of::<Result<Projection, ModelVisitError<Domain, Visitor>>>();
            let selecting = if selecting_fault > checking_success {
                selecting_fault
            } else {
                checking_success
            };
            let verdict = if selecting > returned {
                selecting
            } else {
                returned
            };
            crate::checked_workspace_size(0, &[size_of::<Self>(), verdict])
        }
        .map_err(record_located)?;
        let grant = context
            .reserve(1, bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let grant = grant?;
        Ok(std::ops::ControlFlow::Continue(Self {
            failure: None,
            earlier_projection: None,
            _grant: grant,
            typed_failure: crate::TypedFailureCapture::new(),
            _scope: RootScope::enter(),
        }))
    }

    pub(super) fn finish<Domain: Error + 'static>(
        mut self,
        projected: Result<Projection, ModelProjectionError<Domain>>,
    ) -> Result<Projection, ModelVisitError<Domain, Visitor>> {
        if let Some(source) = self.earlier_projection.take() {
            drop(projected);
            return Err(ModelVisitError::Model(source.into()));
        }
        match self.failure.take() {
            Some(source) => {
                drop(projected);
                Err(ModelVisitError::Visitor { source })
            }
            None => projected.map_err(ModelVisitError::from),
        }
    }
}
