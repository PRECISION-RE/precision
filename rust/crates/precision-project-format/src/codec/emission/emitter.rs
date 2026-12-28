use std::ops::ControlFlow;

use precision_decimal_integer::with_decimal_text;
use precision_wire_model::{
    Projection, SourceContext, WireCharacters, WireNode, WireSequence, WireText,
    try_visit_characters, try_visit_elements, try_visit_elements_in, try_visit_text_in,
};

use super::EmissionSink;
use super::constants::{CLOSE_ARRAY, COMMA, FALSE_TOKEN, NULL_TOKEN, OPEN_ARRAY, TRUE_TOKEN};
use crate::codec::EmissionError;

/// Writes the canonical form of one scoped projection, stopping at the first failure.
///
/// The caller's cancellation is polled during projection and text emission.
pub(super) struct Emitter<'sink, 'account> {
    sink: &'sink mut dyn EmissionSink,
    cancellation: &'sink mut dyn FnMut() -> ControlFlow<()>,
    pub(super) context: Option<&'sink SourceContext<'account>>,
}

impl<'sink, 'account> Emitter<'sink, 'account> {
    pub(super) fn new(
        sink: &'sink mut dyn EmissionSink,
        cancellation: &'sink mut dyn FnMut() -> ControlFlow<()>,
        context: Option<&'sink SourceContext<'account>>,
    ) -> Self {
        Self {
            sink,
            cancellation,
            context,
        }
    }
    pub(super) fn write(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        self.sink.accept(bytes)
    }

    pub(super) fn checkpoint(&mut self) -> Result<(), EmissionError> {
        if (self.cancellation)().is_break() {
            return Err(EmissionError::Stopped);
        }
        Ok(())
    }

    /// Writes one node of the projection in canonical form, after the caller's cancellation is checked.
    pub(super) fn node(&mut self, node: WireNode<'_>) -> Result<(), EmissionError> {
        self.checkpoint()?;
        match node {
            WireNode::Null => self.write(NULL_TOKEN),
            WireNode::Boolean(true) => self.write(TRUE_TOKEN),
            WireNode::Boolean(false) => self.write(FALSE_TOKEN),
            WireNode::Signed(value) => self.integer(value < 0, value.unsigned_abs()),
            WireNode::Unsigned(value) => self.integer(false, value),
            WireNode::Signed128(value) => {
                with_decimal_text(value, |digits| self.decimal_text(digits))
            }
            WireNode::Unsigned128(value) => {
                with_decimal_text(value, |digits| self.decimal_text(digits))
            }
            WireNode::Float32(value) => self.float32(value),
            WireNode::Float64(value) => self.float64(value),
            WireNode::Text(text) => self.text(text),
            WireNode::Sequence(sequence) => self.sequence(sequence),
            WireNode::Object(object) => self.object(object),
        }
    }
    fn sequence(&mut self, sequence: &dyn WireSequence) -> Result<(), EmissionError> {
        self.write(OPEN_ARRAY)?;
        let mut first = true;
        let context = self.context;
        let mut consume = |element: WireNode<'_>| {
            if !std::mem::replace(&mut first, false) {
                self.write(COMMA)?;
            }
            self.node(element)?;
            Ok(ControlFlow::Continue(()))
        };
        let projected = match context {
            Some(context) => try_visit_elements_in(context, sequence, &mut consume),
            None => try_visit_elements(sequence, &mut consume),
        }?;
        match projected {
            Projection::Completed => self.write(CLOSE_ARRAY),
            Projection::Stopped => Err(EmissionError::Stopped),
        }
    }
    pub(super) fn text(&mut self, text: WireText<'_>) -> Result<(), EmissionError> {
        self.quoted(|emitter| match text {
            WireText::Utf8(value) => {
                for character in value.chars() {
                    emitter.character(character)?;
                }
                Ok(())
            }
            WireText::Characters(characters) => emitter.characters(characters),
        })
    }

    pub(super) fn characters(
        &mut self,
        characters: &dyn WireCharacters,
    ) -> Result<(), EmissionError> {
        let context = self.context;
        let mut consume = |character| {
            self.character(character)?;
            Ok(ControlFlow::Continue(()))
        };
        let projected = match context {
            Some(context) => {
                try_visit_text_in(context, WireText::Characters(characters), &mut consume)
            }
            None => try_visit_characters(characters, &mut consume),
        }?;
        match projected {
            Projection::Completed => Ok(()),
            Projection::Stopped => Err(EmissionError::Stopped),
        }
    }

    fn decimal_text(&mut self, digits: &str) -> Result<(), EmissionError> {
        self.quoted(|emitter| emitter.write(digits.as_bytes()))
    }
}
