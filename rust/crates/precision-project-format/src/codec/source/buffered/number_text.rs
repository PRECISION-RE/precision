use std::ops::ControlFlow;

use precision_wire_model::{CharacterVisitor, WireCharacters};

#[derive(Debug)]
pub(super) struct NumberText<'source>(pub(super) &'source str);

impl WireCharacters for NumberText<'_> {
    fn utf8_len(&self) -> usize {
        self.0.len()
            + usize::from(
                self.0
                    .split_once(['e', 'E'])
                    .is_some_and(|(_, exponent)| !exponent.starts_with(['+', '-'])),
            )
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        let Some((mantissa, exponent)) = self.0.split_once(['e', 'E']) else {
            for scalar in self.0.chars() {
                visitor(scalar)?;
            }
            return ControlFlow::Continue(());
        };
        for scalar in mantissa.chars() {
            visitor(scalar)?;
        }
        visitor('e')?;
        if !exponent.starts_with(['+', '-']) {
            visitor('+')?;
        }
        for scalar in exponent.chars() {
            visitor(scalar)?;
        }
        ControlFlow::Continue(())
    }
}
