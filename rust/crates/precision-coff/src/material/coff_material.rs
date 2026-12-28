use bon::Builder;
use object::FileKind;
use object::read::coff::{CoffBigFile, CoffFile, CoffHeader, ImportFile};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBound;

use super::material_kind::MaterialKind;
use super::object_file::ObjectFile;
use super::symbol_boundaries::symbol_boundaries;
use crate::CoffFunctionDefinition;
use crate::{CoffReadError, CoffSymbolRecord, CoffSymbolRecords};

/// Original object bytes or a separately classified short import declaration.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffMaterial<'data> {
    bytes: &'data [u8],
    pub(crate) kind: MaterialKind<'data>,
    pub(crate) primary_symbols: Vec<bool>,
}

impl<'data> CoffMaterial<'data> {
    /// Reach declarations for a complete material read and its positional records.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        crate::admission::resource_declarations()
    }

    /// Validate original object tables and complete primary-plus-auxiliary symbol spans.
    ///
    /// # Errors
    /// Malformed COFF or import records, unsupported format, or the original pass refusal.
    pub fn parse(bytes: &'data [u8], budget: &mut PassBudget<'_>) -> Result<Self, CoffReadError> {
        budget.checkpoint()?;
        budget.context().check_bound(
            ResourceBound::InputSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )?;
        let format = match FileKind::parse(bytes) {
            Ok(format) => format,
            Err(_)
                if object::read::coff::anon_object_class_id(bytes)
                    == Ok(object::pe::ANON_OBJECT_HEADER_BIGOBJ_CLASS_ID) =>
            {
                FileKind::CoffBig
            }
            Err(_)
                if bytes.get(..size_of::<u16>())
                    == Some(&object::pe::IMAGE_FILE_MACHINE_UNKNOWN.0.to_le_bytes()) =>
            {
                FileKind::Coff
            }
            Err(source) => return Err(CoffReadError::Format(source)),
        };
        let kind = match format {
            FileKind::Coff => MaterialKind::Object(ObjectFile::Ordinary(
                CoffFile::parse(bytes).map_err(CoffReadError::Object)?,
            )),
            FileKind::CoffBig => MaterialKind::Object(ObjectFile::Big(
                CoffBigFile::parse(bytes).map_err(CoffReadError::Object)?,
            )),
            FileKind::CoffImport => {
                let header = object::pe::ImportObjectHeader::parse(bytes, &mut 0)
                    .map_err(CoffReadError::Import)?;
                MaterialKind::Import {
                    header,
                    record: ImportFile::parse(bytes).map_err(CoffReadError::Import)?,
                }
            }
            kind => return Err(CoffReadError::UnsupportedFormat { kind }),
        };
        budget.charge::<Self>(0)?;
        match &kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => validate_count(file)?,
            MaterialKind::Object(ObjectFile::Big(file)) => validate_count(file)?,
            MaterialKind::Import { .. } => {}
        }
        let primary_symbols = match &kind {
            MaterialKind::Object(file) => symbol_boundaries(file, bytes, budget)?,
            MaterialKind::Import { .. } => Vec::new(),
        };
        let material = Self::builder()
            .bytes(bytes)
            .kind(kind)
            .primary_symbols(primary_symbols)
            .build();
        budget.checkpoint()?;
        Ok(material)
    }

    /// Complete unchanged material bytes, including original tables and overlays.
    pub const fn bytes(&self) -> &'data [u8] {
        self.bytes
    }

    /// Actual ordinary, big-object or short-import format.
    pub const fn format(&self) -> FileKind {
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(_)) => FileKind::Coff,
            MaterialKind::Object(ObjectFile::Big(_)) => FileKind::CoffBig,
            MaterialKind::Import { .. } => FileKind::CoffImport,
        }
    }

    /// Short import declaration; an import never supplies object symbol records.
    pub const fn import(&self) -> Option<&ImportFile<'data>> {
        match &self.kind {
            MaterialKind::Import { record, .. } => Some(record),
            MaterialKind::Object(_) => None,
        }
    }

    /// Positional object symbols with their complete raw auxiliary records.
    pub fn symbols(&self) -> Option<CoffSymbolRecords<'_, 'data>> {
        match &self.kind {
            MaterialKind::Object(file) => Some(
                CoffSymbolRecords::builder()
                    .file(file)
                    .bytes(self.bytes)
                    .build(),
            ),
            MaterialKind::Import { .. } => None,
        }
    }

    /// Complete primary record at its original raw table index; short imports have none.
    ///
    /// # Errors
    /// Absent or auxiliary index, malformed original record, or the original pass refusal.
    pub fn symbol(
        &self,
        index: object::SymbolIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffSymbolRecord<'data>>, CoffReadError> {
        budget.checkpoint()?;
        let MaterialKind::Object(file) = &self.kind else {
            return Ok(None);
        };
        match self.primary_symbols.get(index.0) {
            None => return Err(CoffReadError::SymbolIndex { index }),
            Some(false) => return Err(CoffReadError::SymbolAuxiliary { index }),
            Some(true) => {}
        }
        CoffSymbolRecords::builder()
            .file(file)
            .bytes(self.bytes)
            .index(index)
            .build()
            .next_record(budget)
    }

    /// Original declared function auxiliary at a primary index, without extent qualification.
    ///
    /// # Errors
    /// Absent/auxiliary index, unsupported auxiliary count, native read or original pass refusal.
    pub fn function_definition(
        &self,
        index: object::SymbolIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffFunctionDefinition<'data>>, CoffReadError> {
        let Some(original) = self.symbol(index, budget)? else {
            return Ok(None);
        };
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => {
                crate::functions::read_definition(file, original, budget)
            }
            MaterialKind::Object(ObjectFile::Big(file)) => {
                crate::functions::read_definition(file, original, budget)
            }
            MaterialKind::Import { .. } => Ok(None),
        }
    }

    /// Original section headers; raw backing and COMDAT flags are not function extents.
    pub fn section_headers(&self) -> Option<&'data [object::pe::ImageSectionHeader]> {
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => {
                Some(file.coff_section_table().iter().as_slice())
            }
            MaterialKind::Object(ObjectFile::Big(file)) => {
                Some(file.coff_section_table().iter().as_slice())
            }
            MaterialKind::Import { .. } => None,
        }
    }

    /// Actual raw machine discriminator, including machine-zero alias objects.
    pub fn machine(&self) -> object::pe::Machine {
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => file.coff_header().machine(),
            MaterialKind::Object(ObjectFile::Big(file)) => file.coff_header().machine(),
            MaterialKind::Import { header, .. } => header.machine.get(object::LittleEndian),
        }
    }

    /// Original short-import header, preserving name transformation and raw flags.
    pub const fn import_header(&self) -> Option<&'data object::pe::ImportObjectHeader> {
        match &self.kind {
            MaterialKind::Import { header, .. } => Some(header),
            MaterialKind::Object(_) => None,
        }
    }
}

fn validate_count<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
) -> Result<(), CoffReadError> {
    let declared = file.coff_header().number_of_symbols();
    let backed = file.coff_symbol_table().len();
    if usize::try_from(declared).ok() != Some(backed) {
        return Err(CoffReadError::SymbolTableCount { declared, backed });
    }
    Ok(())
}
