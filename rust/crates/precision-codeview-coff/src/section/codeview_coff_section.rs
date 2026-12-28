use bon::Builder;
use object::SectionIndex;
use precision_codeview::{CodeViewDebugSection, CodeViewSubsection};
use precision_coff::{CoffMaterial, CoffRelocationRecord, CoffSection, CoffSectionBacking};
use precision_pass_host::PassBudget;

use super::{CodeViewCoffStream, read_stream::read_stream};
use crate::{CodeViewCoffReadError, DEBUG_S_SECTION_NAME, location::RelocationIndex};

/// Complete original embedded section with all stream records and per-procedure relations.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffSection<'material, 'data> {
    material: &'material CoffMaterial<'data>,
    section: CoffSection<'data>,
    subsections: Vec<CodeViewSubsection<'data>>,
    relocations: Vec<CoffRelocationRecord<'data>>,
    streams: Vec<CodeViewCoffStream<'data>>,
}

impl<'material, 'data> CodeViewCoffSection<'material, 'data> {
    /// Reach declarations of complete embedded records and their original body backing.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        let mut declarations = CoffMaterial::resource_declarations();
        declarations.extend(&CodeViewDebugSection::resource_declarations());
        declarations
            .extend(&precision_function_bodies::FunctionBodyContent::resource_declarations());
        declarations
    }

    /// Read an original debug section; a short import has no object section.
    ///
    /// # Errors
    /// Original COFF/CodeView framing failure, wrong section, missing backing, or pass stop.
    pub fn parse(
        material: &'material CoffMaterial<'data>,
        index: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Self>, CodeViewCoffReadError> {
        let Some(section) = material.section(index, budget)? else {
            return Ok(None);
        };
        if section.name != DEBUG_S_SECTION_NAME {
            return Err(CodeViewCoffReadError::SectionKind { section: index });
        }
        let CoffSectionBacking::Backed {
            bytes,
            offset: origin,
        } = section.backing
        else {
            return Err(CodeViewCoffReadError::DebugBacking { section: index });
        };
        let debug = CodeViewDebugSection::parse(bytes, origin, budget)?;
        let mut relocations = Vec::new();
        if let Some(mut cursor) = material.relocations(index, budget)? {
            while let Some(record) = cursor.next_record(budget)? {
                budget.charge_storage::<CoffRelocationRecord<'data>>(0)?;
                relocations.push(record);
            }
        }
        let relocation_index = RelocationIndex::parse(&relocations, budget)?;
        let mut streams = Vec::new();
        if let Some(cursor) = debug.symbols(budget)? {
            let stream = read_stream(cursor, material, origin, &relocation_index, budget)?;
            budget.charge_storage::<CodeViewCoffStream<'data>>(0)?;
            streams.push(stream);
        }
        let mut subsections = Vec::new();
        if let Some(mut cursor) = debug.subsections(budget)? {
            while let Some(subsection) = cursor.next_subsection(budget)? {
                if let Some(symbols) = subsection.symbols(budget)? {
                    let stream = read_stream(symbols, material, origin, &relocation_index, budget)?;
                    budget.charge_storage::<CodeViewCoffStream<'data>>(0)?;
                    streams.push(stream);
                }
                budget.charge_storage::<CodeViewSubsection<'data>>(0)?;
                subsections.push(subsection);
            }
        }
        budget.charge::<Self>(0)?;
        Ok(Some(
            Self::builder()
                .material(material)
                .section(section)
                .subsections(subsections)
                .relocations(relocations)
                .streams(streams)
                .build(),
        ))
    }

    /// Complete unchanged original material backing the section.
    pub const fn material(&self) -> &'material CoffMaterial<'data> {
        self.material
    }
    /// Original section header, name and complete backing.
    pub const fn section(&self) -> CoffSection<'data> {
        self.section
    }
    /// Every original C13 subsection, including ignored and unknown kinds.
    pub fn subsections(&self) -> &[CodeViewSubsection<'data>] {
        &self.subsections
    }
    /// Every original debug-section relocation, including no-write records.
    pub fn relocations(&self) -> &[CoffRelocationRecord<'data>] {
        &self.relocations
    }
    /// Separate original symbol streams with all records and admission outcomes.
    pub fn streams(&self) -> &[CodeViewCoffStream<'data>] {
        &self.streams
    }
}

impl<'data> CodeViewCoffSection<'_, 'data> {
    /// The streams of the section, owned, so that their refusals move into the caller's own typed record.
    pub fn into_streams(self) -> Vec<CodeViewCoffStream<'data>> {
        self.streams
    }
}
