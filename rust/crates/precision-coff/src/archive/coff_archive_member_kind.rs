/// Ordinary payload versus original hidden archive-directory metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffArchiveMemberKind {
    /// Linker/name metadata before the first native ordinary member.
    Metadata,
    /// Ordinary archive member; its payload type is still unqualified.
    Member,
}
