use super::error::PassStop;
use super::pass_context::PassContext;
use crate::identity::PassIdentity;
use std::ops::ControlFlow;

/// A unit of analysis the host can run.
pub trait Pass {
    /// What the pass produces.
    type Output;

    /// The identity of the pass, constant for its lifetime.
    fn identity(&self) -> &PassIdentity;

    /// Union of the resource reach sites this producer and its providers can execute.
    ///
    /// An empty declaration admits no resource access beyond the host's deadline.
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        precision_resource_bounds::BoundDeclarations::default()
    }

    /// Runs the pass.
    /// A neutral stop returns `ControlFlow::Break` without an output.
    ///
    /// A long pass calls [`PassContext::checkpoint`] often enough to stop soon after its budget is spent.
    ///
    /// # Errors
    ///
    /// [`PassStop`] when the pass stops before its output: its deadline, a bound or a failure of its own.
    fn run(&self, context: &PassContext) -> Result<ControlFlow<(), Self::Output>, PassStop>;
}
