use precision_pass_host::{Pass, PassContext, PassIdentity, PassStop};
use precision_resource_bounds::BoundDeclarations;

/// Host boundary enclosing provider declarations and native preparation.
#[derive(Debug, bon::Builder)]
pub(crate) struct NativeExecutionPass {
    identity: PassIdentity,
}

impl Pass for NativeExecutionPass {
    type Output = ();

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> BoundDeclarations {
        super::resource_declarations::retention_declarations()
    }

    fn run(&self, context: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
        context.checkpoint().map(std::ops::ControlFlow::Continue)
    }
}
