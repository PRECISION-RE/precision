use precision_claims::ResolvedFact;

/// What the project knows about one element after arbitration: the facts of its name and of its comments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotations {
    name: Option<ResolvedFact>,
    comments: Option<ResolvedFact>,
}

#[bon::bon]
impl Annotations {
    /// The annotations with the given facts.
    #[must_use]
    #[builder]
    pub fn new(name: Option<ResolvedFact>, comments: Option<ResolvedFact>) -> Self {
        Self { name, comments }
    }

    /// The resolved name fact, `None` when no claim names the element.
    #[must_use]
    pub const fn name(&self) -> Option<&ResolvedFact> {
        self.name.as_ref()
    }

    /// The resolved comment fact, `None` when no claim comments the element.
    #[must_use]
    pub const fn comments(&self) -> Option<&ResolvedFact> {
        self.comments.as_ref()
    }
}
