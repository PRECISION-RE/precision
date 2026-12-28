/// Which evaluated address placed the anchor of a table segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffTableStartKind {
    /// The evaluated destination of the dispatch field is itself an absolute address field.
    DestinationField,
    /// The value of the dispatch target symbol is an absolute address field.
    TargetSymbolField,
}
