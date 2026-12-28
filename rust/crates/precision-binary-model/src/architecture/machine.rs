/// The processor family an image is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Machine {
    /// 32-bit x86.
    I386,
    /// Another family, by its machine number in the file header.
    Other(u16),
}
