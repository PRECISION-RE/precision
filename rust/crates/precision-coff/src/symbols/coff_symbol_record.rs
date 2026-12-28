use bon::Builder;
use object::SymbolIndex;
use precision_binary_model::FileOffset;

use super::CoffNameOrigin;

/// One original primary symbol and its uninterpreted auxiliary record bytes.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffSymbolRecord<'data> {
    /// Original raw table index, counting auxiliary records.
    pub index: SymbolIndex,
    /// Exact primary-symbol byte offset in this object.
    pub file_offset: FileOffset,
    /// Complete original primary-symbol bytes.
    pub raw_record: &'data [u8],
    /// Exact bounded name bytes without a text conversion.
    pub name: &'data [u8],
    /// Original inline/string-table name encoding.
    pub name_origin: CoffNameOrigin,
    /// Raw signed section domain, including undefined, absolute and debug values.
    pub section_number: object::pe::SymbolSection,
    /// Raw section-relative offset, absolute value or common-symbol size.
    pub value: u32,
    /// Raw storage-class discriminator.
    pub storage_class: object::pe::SymbolClass,
    /// Complete raw symbol type, without a function-extent inference.
    pub symbol_type: object::pe::SymbolType,
    /// Complete original auxiliary records, retaining unknown formats.
    pub auxiliary_records: &'data [u8],
}
