/// Items of one kind that a catalogue read holds, or leaves in the store.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Part<T> {
    /// Decoded and held by the catalogue.
    Loaded(T),
    /// Not read by this catalogue; a request for it is a typed refusal.
    Stored,
}

impl<T> Part<T> {
    /// The held value, `None` when the part is stored.
    pub(crate) const fn loaded(&self) -> Option<&T> {
        match self {
            Self::Loaded(value) => Some(value),
            Self::Stored => None,
        }
    }
}
