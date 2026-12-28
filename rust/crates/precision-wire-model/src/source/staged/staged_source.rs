use crate::SourceNode;

/// Borrowed format representation before input-ordered model acquisition.
///
/// This witness establishes neither complete acquisition nor model/resource admission.
///
/// Construction requires the checked provider entrance.
///
/// ```compile_fail
/// use precision_wire_model::{SourceNode, StagedSource};
/// let _ = StagedSource::new(SourceNode::Null);
/// ```
///
/// Prepared source cannot escape its callback.
///
/// ```compile_fail
/// use precision_wire_model::{SourceValue, StagedSource, stage_source};
/// use std::ops::ControlFlow;
/// fn escape(source: &impl SourceValue) -> StagedSource<'_> {
///     let mut retained = None;
///     stage_source(source, &mut |prepared| {
///         retained = Some(prepared);
///         ControlFlow::Continue(())
///     }).unwrap();
///     retained.unwrap()
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct StagedSource<'scope> {
    node: SourceNode<'scope>,
}

impl<'scope> StagedSource<'scope> {
    pub(in crate::source) fn new(node: SourceNode<'scope>) -> Self {
        Self { node }
    }

    /// Borrowed structure within the original prepared source scope.
    #[must_use]
    pub const fn node(self) -> SourceNode<'scope> {
        self.node
    }
}
