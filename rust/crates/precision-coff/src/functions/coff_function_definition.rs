use object::{LittleEndian, SymbolIndex};
use precision_binary_model::{ByteCount, FileOffset};

use crate::CoffSymbolRecord;

/// Original declared function auxiliary fields, without executable extent qualification.
#[derive(Debug, Clone, Copy, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffFunctionDefinition<'data> {
    original: CoffSymbolRecord<'data>,
    auxiliary: &'data object::pe::ImageAuxSymbolFunction,
}

impl<'data> CoffFunctionDefinition<'data> {
    /// Complete original primary symbol and declared auxiliary bytes, including record padding.
    pub const fn original(&self) -> CoffSymbolRecord<'data> {
        self.original
    }

    /// Native original function-definition auxiliary layout.
    pub const fn auxiliary(&self) -> &'data object::pe::ImageAuxSymbolFunction {
        self.auxiliary
    }

    /// Declared executable code size, retaining zero without extent promotion.
    pub fn total_size(&self) -> ByteCount {
        ByteCount::new(u64::from(self.auxiliary.total_size.get(LittleEndian)))
    }

    /// Raw symbol-table index of the declared begin-function record.
    pub fn tag_index(&self) -> SymbolIndex {
        SymbolIndex(self.auxiliary.tag_index.get(LittleEndian) as usize)
    }

    /// Raw symbol-table link to the next function, never a byte endpoint.
    pub fn next_function(&self) -> SymbolIndex {
        SymbolIndex(self.auxiliary.pointer_to_next_function.get(LittleEndian) as usize)
    }

    /// Original file offset of the declared COFF line-number entry.
    pub fn line_number_offset(&self) -> FileOffset {
        FileOffset::new(u64::from(
            self.auxiliary.pointer_to_linenumber.get(LittleEndian),
        ))
    }
}
