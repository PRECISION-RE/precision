use std::ops::ControlFlow;

use crate::SourceValue;

/// Borrowed decoder of the tag of a tagged source.
pub(crate) type TagDecoder<'call, Tag, E> =
    &'call mut dyn FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>;

/// Decoder of a tag that reads and writes the state its caller lends.
pub(crate) type DecodeStep<State, Tag, E> =
    fn(&mut State, &dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>;
