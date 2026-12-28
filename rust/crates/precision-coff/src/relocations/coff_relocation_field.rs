/// Complete original encoded addend or explicit unsupported/no-write semantics.
#[derive(Debug, Clone, Copy)]
pub enum CoffRelocationField<'data> {
    /// Architectural padding/no-op; no bytes or symbol are dereferenced.
    NoWrite,
    /// Original unsigned field bits; length preserves the actual encoded width.
    Encoded {
        /// Complete original little-endian field, without normalized REL32 correction.
        bytes: &'data [u8],
        /// Original unsigned implicit addend bit pattern.
        bits: u32,
    },
    /// Exact raw type/machine retained without fabricating its width or equation.
    Unsupported {
        /// Original raw machine.
        machine: object::pe::Machine,
        /// Original raw relocation type.
        typ: object::pe::RelocationType,
    },
}
