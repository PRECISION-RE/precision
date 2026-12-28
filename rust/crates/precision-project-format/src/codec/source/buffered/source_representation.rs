#[derive(Debug, Clone, Copy, Default)]
pub(in crate::codec::source) enum SourceRepresentation {
    #[default]
    Direct,
    Buffered,
}
