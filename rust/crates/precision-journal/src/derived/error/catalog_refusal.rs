/// The figure of the catalogue an optional write would take past its ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum CatalogFigure {
    /// `N`, the namespace headers, past the ceiling of the count limit.
    Namespaces,
    /// `W = O + E`, the output bytes and the reserve, past the ceiling of the byte limit.
    ReservedBytes,
    /// `O`, the output bytes, grown while the reserved bytes were already over the byte limit.
    OutputBytes,
}

impl CatalogFigure {
    /// The name of the figure and the unit it is judged in.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Namespaces => "namespaces (N)",
            Self::ReservedBytes => "output and reserved bytes (W)",
            Self::OutputBytes => "output bytes (O)",
        }
    }
}

/// An optional write the catalogue declined because it would take a figure past what the limit allows or past what
/// the catalogue already held, whichever is larger.
///
/// The configured limit, the ceiling in force and the figure before and after the write are all named, so that a
/// reader sees which of the two the write ran into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, serde::Serialize)]
#[error(
    "the derived catalogue declines a write that takes its {} to {attempted}: {before} before, a ceiling of {ceiling} from the configured limit of {configured_limit} or the {before} it held",
    figure.name()
)]
pub struct CatalogRefusal {
    /// The figure that would pass its ceiling.
    pub figure: CatalogFigure,
    /// The limit as configured.
    pub configured_limit: u64,
    /// The ceiling in force: the configured limit, or what the catalogue held before the write when that is larger.
    pub ceiling: u64,
    /// The figure before the write.
    pub before: u64,
    /// The figure the write would reach.
    pub attempted: u64,
}
