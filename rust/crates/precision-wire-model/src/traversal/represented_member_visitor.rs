use std::ops::ControlFlow;

use super::{WireText, WireValue};

/// Callback for a represented name and its scoped value provider.
pub type RepresentedMemberVisitor<'a> =
    dyn FnMut(WireText<'_>, &dyn WireValue) -> ControlFlow<()> + 'a;
