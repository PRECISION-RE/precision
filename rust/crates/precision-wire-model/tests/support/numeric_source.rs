use std::cell::Cell;
use std::ops::ControlFlow;

use super::wire_model::{
    BufferedConsumption, BufferedSourceError, ProjectionError, SourceNode, SourceValue,
    SourceVisitor,
};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct Source<'observe> {
    calls: &'observe Cell<usize>,
    spelling: &'static str,
    metadata_calls: Option<&'observe Cell<usize>>,
}

impl<'observe> Source<'observe> {
    pub(super) fn new(calls: &'observe Cell<usize>, spelling: &'static str) -> Self {
        Self::builder().calls(calls).spelling(spelling).build()
    }

    pub(super) fn observe_metadata(mut self, calls: &'observe Cell<usize>) -> Self {
        self.metadata_calls = Some(calls);
        self
    }
}

impl SourceValue for Source<'_> {
    fn buffered_consumption(&self) -> BufferedConsumption {
        if let Some(calls) = self.metadata_calls {
            calls.set(calls.get() + 1);
        }
        BufferedConsumption::Owned
    }

    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.calls.set(self.calls.get() + 1);
        visitor(SourceNode::Number(self.spelling))
    }

    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        Ok(self.visit_source_root(visitor))
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_root(visitor))
    }
}

#[test]
fn metadata_observation_is_independent_from_root_delivery() {
    let roots = Cell::new(0);
    let metadata = Cell::new(0);
    let source = Source::new(&roots, "7").observe_metadata(&metadata);
    assert_eq!(source.buffered_consumption(), BufferedConsumption::Owned);
    assert_eq!(metadata.get(), 1);
    assert_eq!(roots.get(), 0);
}
