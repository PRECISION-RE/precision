use std::collections::BTreeMap;

use crate::CoffSectionIndex;

use super::{CoffComdatIssue, CoffComdatSection};
use crate::{CoffMaterial, CoffSectionDefinition};

/// Complete original section association graph; roots certify link structure only.
#[derive(Debug, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffComdatGraph<'source, 'data> {
    pub(crate) material: &'source CoffMaterial<'data>,
    pub(crate) sections: BTreeMap<CoffSectionIndex, CoffComdatSection<'data>>,
    pub(crate) unplaced_definitions: Vec<CoffSectionDefinition<'data>>,
    pub(crate) issues: Vec<CoffComdatIssue>,
}

impl<'source, 'data> CoffComdatGraph<'source, 'data> {
    /// Actual original source material.
    pub const fn material(&self) -> &'source CoffMaterial<'data> {
        self.material
    }

    /// All original sections, including non-COMDAT and unbacked contributions.
    pub fn sections(&self) -> &BTreeMap<CoffSectionIndex, CoffComdatSection<'data>> {
        &self.sections
    }

    /// Original declarations whose owning sections are absent.
    pub fn unplaced_definitions(&self) -> &[CoffSectionDefinition<'data>] {
        &self.unplaced_definitions
    }

    /// Complete semantic association diagnostics, preserving all failed relations.
    pub fn issues(&self) -> &[CoffComdatIssue] {
        &self.issues
    }
}
