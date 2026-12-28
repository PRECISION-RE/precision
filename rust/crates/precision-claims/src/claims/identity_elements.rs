use std::{convert::Infallible, error::Error, ops::ControlFlow};

/// Counted fixed semantic elements of one typed identity sequence.
pub(crate) trait IdentityElements {
    /// One fixed semantic input to the field encoder.
    type Element;
    /// Original count or replay refusal.
    type Error: Error + 'static;
    /// Stop a replay can report, uninhabited for an owned sequence.
    type Stop;

    /// Complete number of semantic elements.
    fn element_count(&self) -> Result<ControlFlow<Self::Stop, u64>, Self::Error>;
    /// Visits the complete original order or retains its producer refusal.
    fn visit_elements(
        self,
        visitor: &mut dyn FnMut(Self::Element),
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
}

impl<Elements: ExactSizeIterator> IdentityElements for Elements {
    type Element = Elements::Item;
    type Error = Infallible;
    type Stop = Infallible;

    fn element_count(&self) -> Result<ControlFlow<Infallible, u64>, Self::Error> {
        Ok(ControlFlow::Continue(self.len() as u64))
    }

    fn visit_elements(
        self,
        visitor: &mut dyn FnMut(Self::Element),
    ) -> Result<ControlFlow<Infallible>, Self::Error> {
        self.for_each(visitor);
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
mod tests;
