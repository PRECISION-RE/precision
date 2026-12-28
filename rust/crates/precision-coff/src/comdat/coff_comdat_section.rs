use crate::CoffSectionIndex;
use object::LittleEndian;

use crate::{CoffSection, CoffSectionDefinition};

/// Original section and declarations with an optional structurally qualified COMDAT root.
#[derive(Debug, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffComdatSection<'data> {
    pub(crate) section: CoffSection<'data>,
    pub(crate) definitions: Vec<CoffSectionDefinition<'data>>,
    pub(crate) root: Option<CoffSectionIndex>,
}

impl<'data> CoffComdatSection<'data> {
    /// Complete original header, name and backing status.
    pub const fn section(&self) -> CoffSection<'data> {
        self.section
    }

    /// Every recognized original declaration, including duplicates.
    pub fn definitions(&self) -> &[CoffSectionDefinition<'data>] {
        &self.definitions
    }

    /// Declared parent when one unambiguous associative definition exists.
    pub fn declared_parent(&self) -> Option<CoffSectionIndex> {
        self.sole_definition()
            .and_then(CoffSectionDefinition::association)
    }

    /// Valid association-chain termination, without code extent or linker selection proof.
    pub const fn root(&self) -> Option<CoffSectionIndex> {
        self.root
    }

    pub(super) fn sole_definition(&self) -> Option<&CoffSectionDefinition<'data>> {
        self.definitions
            .first()
            .filter(|_| self.definitions.len() == 1)
    }

    pub(super) fn is_comdat(&self) -> bool {
        self.section
            .header
            .characteristics
            .get(LittleEndian)
            .contains(object::pe::IMAGE_SCN_LNK_COMDAT)
    }
}
