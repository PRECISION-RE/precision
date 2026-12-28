use std::ops::ControlFlow;

use crate::WireValue;

/// Consumer of one projected value, which stops the projection or refuses it.
pub(crate) type ValueConsumer<'call, Refusal> =
    &'call mut dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, Refusal>;
