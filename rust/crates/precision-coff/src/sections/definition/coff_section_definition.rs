use object::LittleEndian;
use precision_binary_model::ByteCount;

use crate::{CoffSectionIndex, CoffSymbolRecord};

/// Original section auxiliary and declared association, without ownership qualification.
#[derive(Debug, Clone, Copy, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffSectionDefinition<'data> {
    original: CoffSymbolRecord<'data>,
    auxiliary: &'data object::pe::ImageAuxSymbolSection,
    association: Option<CoffSectionIndex>,
}

impl<'data> CoffSectionDefinition<'data> {
    /// Complete original primary and auxiliary bytes, including physical record padding.
    pub const fn original(&self) -> CoffSymbolRecord<'data> {
        self.original
    }

    /// Native section auxiliary, preserving selection, reserved and association fields.
    pub const fn auxiliary(&self) -> &'data object::pe::ImageAuxSymbolSection {
        self.auxiliary
    }

    /// Declared section contribution length, without code or function extent promotion.
    pub fn length(&self) -> ByteCount {
        ByteCount::new(u64::from(self.auxiliary.length.get(LittleEndian)))
    }

    /// Original associative destination, including zero or absent section indices.
    ///
    /// Ordinary objects use the low word; big objects include the high word.
    pub const fn association(&self) -> Option<CoffSectionIndex> {
        self.association
    }
}
