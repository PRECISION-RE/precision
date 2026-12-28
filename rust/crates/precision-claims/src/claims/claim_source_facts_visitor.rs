use std::ops::ControlFlow;

use precision_wire_model::WireValue;

use super::ClaimSourceFacts;

/// Scoped consumer of fixed claim facts and their completely validated wire projection.
pub type ClaimSourceFactsVisitor<'visitor, VisitorError> = dyn FnMut(&ClaimSourceFacts, &dyn WireValue) -> Result<ControlFlow<()>, VisitorError>
    + 'visitor;
