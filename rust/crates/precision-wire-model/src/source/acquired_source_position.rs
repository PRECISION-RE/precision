use std::marker::PhantomData;

use super::SourcePosition;

/// An occurrence in a scoped provider whose complete subtree acquisition has succeeded.
#[derive(Debug)]
pub struct AcquiredSourcePosition<'scope> {
    position: SourcePosition,
    provider: *const (),
    _scope: PhantomData<&'scope ()>,
}

impl<'scope> AcquiredSourcePosition<'scope> {
    pub(super) fn new<Provider: ?Sized>(
        position: SourcePosition,
        provider: &'scope Provider,
    ) -> Self {
        Self {
            position,
            provider: std::ptr::from_ref(provider).cast(),
            _scope: PhantomData,
        }
    }

    /// Original position if the receiver is the same provider that acquired the occurrence.
    #[must_use]
    pub fn position_for<Provider: ?Sized>(&self, provider: &Provider) -> Option<SourcePosition> {
        std::ptr::eq(self.provider, std::ptr::from_ref(provider).cast()).then_some(self.position)
    }
}
