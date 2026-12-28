use std::error::Error;
use std::ops::ControlFlow;

use super::{CollectionSourceError, SourceNode, SourceValue, project_source};
use crate::traversal::typed_failure_scope::TypedFailureScope;
use crate::{Projection, ProjectionError, SourceContext, projection_checkpoint};

mod adapter_preparation;
mod child_preparation;
mod consumer;
mod consumer_admission;
mod local;
mod operation;
mod preparation;
pub(super) use adapter_preparation::{
    admit as admit_adapter, bootstrap_bytes as adapter_bootstrap_bytes,
};
pub(super) use child_preparation::{
    CollectionChildPreparation, bootstrap_bytes as child_bootstrap_bytes,
};
pub(super) use consumer_admission::{admit as admit_consumer, admit_bytes as admit_consumer_bytes};
pub(super) use local::visit_local_collection;
pub(super) use preparation::CollectionPreparation;

#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct CollectionState<'capture, E: Error + 'static> {
    #[builder(default)]
    index: usize,
    failure: Option<CollectionSourceError<E>>,
    #[builder(default)]
    stopped: bool,
    #[builder(default)]
    after_stop: bool,
    #[builder(skip = TypedFailureScope::new())]
    typed_failure: TypedFailureScope,
    enclosing_capture: Option<&'capture crate::TypedFailureCapture>,
}

impl<'capture, E: Error + 'static> CollectionState<'capture, E> {
    pub(super) fn new() -> Self {
        Self::builder().build()
    }

    pub(super) fn with_capture(capture: &'capture crate::TypedFailureCapture) -> Self {
        Self::builder().enclosing_capture(capture).build()
    }

    pub(super) fn visit(
        &mut self,
        context: Option<&SourceContext<'_>>,
        element: &dyn SourceValue,
        visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
    ) -> ControlFlow<()> {
        if !self.begin_visit() {
            return ControlFlow::Break(());
        }
        let projected = if let Some(context) = context {
            consumer::project_in(context, self, element, visitor)
        } else {
            let mut consume = consumer::from_state((self, visitor));
            project_source(element, &mut consume)
        };
        self.complete_visit(projected)
    }

    pub(super) fn begin_visit(&mut self) -> bool {
        if self.stopped {
            self.after_stop = true;
            false
        } else {
            true
        }
    }

    pub(super) fn visit_locally(
        &mut self,
        context: &SourceContext<'_>,
        element: &dyn SourceValue,
        visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
    ) -> ControlFlow<()> {
        if !self.begin_visit() {
            return ControlFlow::Break(());
        }
        let projected = match context.require_local_source_checkpoint() {
            Ok(ControlFlow::Continue(())) => {
                let mut deliver =
                    |node: SourceNode<'_>| match context.require_local_source_checkpoint() {
                        Ok(ControlFlow::Continue(())) => self.consume(visitor, node),
                        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                        Err(source) => {
                            crate::traversal::root_scope::record_fault(source);
                            ControlFlow::Break(())
                        }
                    };
                project_source(element, &mut deliver)
            }
            Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
            Err(source) => Err(source),
        };
        self.complete_visit(projected)
    }

    pub(super) fn complete_visit(
        &mut self,
        projected: Result<Projection, ProjectionError>,
    ) -> ControlFlow<()> {
        let flow = match projected {
            Ok(projection) => projection.into(),
            Err(source) => {
                if self.failure.is_none() {
                    self.failure = Some(CollectionSourceError::Projection {
                        index: self.index,
                        source,
                    });
                }
                ControlFlow::Break(())
            }
        };
        self.stopped = flow.is_break();
        self.index += 1;
        flow
    }

    fn consume(
        &mut self,
        visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
        node: SourceNode<'_>,
    ) -> ControlFlow<()> {
        match crate::traversal::root_scope::with_occurrence(self.index, || visitor(node)) {
            Ok(flow) => flow,
            Err(source) => {
                let captured = match self.enclosing_capture {
                    Some(capture) => capture.capture(),
                    None => self.typed_failure.capture(),
                };
                self.failure = match captured {
                    Ok(true) => Some(CollectionSourceError::Element {
                        index: self.index,
                        source,
                    }),
                    Ok(false) => None,
                    Err(source) => Some(CollectionSourceError::Projection {
                        index: self.index,
                        source,
                    }),
                };
                ControlFlow::Break(())
            }
        }
    }

    pub(super) fn finish(
        self,
        produced: ControlFlow<()>,
    ) -> Result<Projection, CollectionSourceError<E>> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if projection_checkpoint()
            .map_err(CollectionSourceError::Producer)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        self.check_completion(produced)
            .map_err(CollectionSourceError::Producer)?;
        Ok(produced.into())
    }

    /// Recognizes provider completion faults while the provider adapter remains resident.
    pub(super) fn check_completion(
        &self,
        produced: ControlFlow<()>,
    ) -> Result<(), ProjectionError> {
        if self.failure.is_some() || projection_checkpoint()?.is_break() {
            return Ok(());
        }
        if self.after_stop || (produced.is_continue() && self.stopped) {
            return Err(ProjectionError::ContinueAfterStop);
        }
        if produced.is_break() && !self.stopped {
            return Err(ProjectionError::ProducerStopped);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::{LimitedScratchAccount, NestedProvider};
    use crate::source_object_root;
    use std::convert::Infallible;

    #[test]
    fn per_item_adapter_environment_is_admitted_before_child_projection() {
        let account = LimitedScratchAccount::new(1024);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = NestedProvider::default();
        let mut state = CollectionState::<Infallible>::new();
        let mut requested = 0;
        let produced = source_object_root(&provider, &mut |node| {
            let SourceNode::Object(object) = node else {
                panic!("object scope")
            };
            object.visit_member_occurrences(&mut |_, occurrence| {
                let payload = [7_u8; 4096];
                let mut visitor = move |_: SourceNode<'_>| {
                    assert_eq!(std::hint::black_box(&payload)[0], 7);
                    Ok(ControlFlow::Continue(()))
                };
                assert!(size_of_val(&visitor) >= 4096);
                requested = consumer::frame_bytes::<Infallible, _>(&visitor).unwrap();
                state.visit(Some(&context), &occurrence, &mut visitor)
            })
        });
        let error = state.finish(produced).unwrap_err();
        assert!(
            matches!(
                error,
                CollectionSourceError::Projection {
                    index: 0,
                    source: ProjectionError::Scratch(_),
                }
            ),
            "{error:?}"
        );
        assert_eq!(account.refusal(), Some((32, requested)));
        assert_eq!(provider.calls.get(), 0);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
        assert!(projection_checkpoint().unwrap().is_continue());
    }
}
