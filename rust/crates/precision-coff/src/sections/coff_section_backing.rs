use precision_binary_model::{ByteCount, FileOffset};

/// Original backed section data versus declared uninitialized or absent bytes.
#[derive(Debug, Clone, Copy)]
pub enum CoffSectionBacking<'data> {
    /// Exact complete file-backed bytes, including a backed empty span.
    Backed {
        /// Original object-file position.
        offset: FileOffset,
        /// Original complete bytes.
        bytes: &'data [u8],
    },
    /// No original bytes supplied by this section.
    Unbacked {
        /// Original declared section size.
        size: ByteCount,
    },
}
