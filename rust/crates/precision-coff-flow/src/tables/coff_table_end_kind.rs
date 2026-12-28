/// What bounds the end of a table segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffTableEndKind {
    /// Ends before the first defined label after the anchor, inside the run.
    Label,
    /// Ends where the run of absolute address fields stops, before the section end.
    RunEnd,
    /// Ends where the run of absolute address fields reaches the section end.
    SectionEnd,
    /// Ends where a four-byte relocation of another type adjoins the run.
    ForeignField,
    /// Ends where the typed index range of the dispatch ends, inside the run that continues past it.
    RangeBound,
}
