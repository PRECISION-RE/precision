use std::ops::ControlFlow;

/// Entry callback whose key/value borrows end before its next invocation.
pub type EntryVisitor<'visitor> = dyn FnMut(&[u8], &[u8]) -> ControlFlow<()> + 'visitor;
