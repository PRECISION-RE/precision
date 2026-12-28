/// Class of one run of original bytes beside a qualified body.
///
/// Each byte of a contribution has exactly one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoffByteClass {
    /// Bytes that no walk reached and that the sole-root proof bounds as padding, or that the decoder proves padding.
    Padding,
    /// Bytes inside a root's own valid declared span that no walk reached, filler included.
    ///
    /// They belong to that root's body and never block it.
    DeclaredUnreached,
    /// Bytes of an instruction that the root's walk reached.
    Instruction,
    /// Bytes of an instruction that an exception entry of the root reached.
    ExceptionEntry,
    /// Bytes of a dispatch table segment that the root's walk followed.
    Table,
    /// Bytes of a byte-index table bounded by the guard of its load.
    ByteTable,
    /// The byte that an address reference into the section names when no walk reaches its target.
    DataReference,
    /// A byte outside every declared span that the decoder does not prove to be padding; it refuses the roots.
    Unclaimed,
}
