use std::ops::ControlFlow;

/// Decoded-character callback; breaking stops traversal immediately.
pub type CharacterVisitor<'a> = dyn FnMut(char) -> ControlFlow<()> + 'a;
