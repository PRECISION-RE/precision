use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use object::{LittleEndian, SectionIndex};
use precision_coff::{
    CoffMaterial, CoffReadError, CoffRelocationRecord, CoffRelocationTarget,
    CoffRelocationTargetError, CoffSectionBacking, CoffSectionOffset,
};
use precision_msvc::{
    MSVC_X86_POINTER_BYTES, SEH_FILTER_WORD, SEH_HANDLER_WORD, SEH_SCOPE_RECORD_BYTES,
    SEH4_HEADER_BYTES, ScopeLayout, decode_seh3_scope_records, seh4_scope_record_count,
};
use precision_msvc_pelite::{
    FuncInfoError, FuncInfoTarget, FuncInfoWalkError, funcinfo_code_targets,
};
use precision_pass_host::{PassBudget, PassStop};

use crate::classification::is_address_reference;
use crate::constants::DEBUG_SECTION_PREFIX;
use crate::declaration::CoffFunctionDeclaration;
use crate::{CoffExtentCause, CoffExtentError, UndecodedTable};

/// The exception entries that the scope tables of one root name, decoded from their own section bytes.
#[derive(Debug, Default)]
pub(super) struct ScopeTables {
    /// Section offsets in the declaring section that a decoded table names as filter, handler or code address.
    pub(super) entries: BTreeSet<CoffSectionOffset>,
    /// Original one-based indices of the associated sections whose table decoded.
    pub(super) decoded: BTreeSet<usize>,
    /// Typed causes of the tables that the root names and that did not decode.
    pub(super) causes: Vec<CoffExtentCause>,
}

/// A scope table: the associated section that holds it, and the section offset where it begins.
#[derive(Debug, Clone, Copy)]
struct Table {
    /// Original one-based section that holds the table.
    section: SectionIndex,
    /// Section offset where the table begins.
    start: usize,
}

/// One relocated field of a table's section: a position inside the table, or an offset of the declaring section.
#[derive(Debug, Clone, Copy)]
enum Field {
    /// The field names a byte of the table, at this offset from the table start.
    Within(usize),
    /// The field names a byte of the declaring section.
    Root(CoffSectionOffset),
}

/// The exception entries that the scope tables of the root name in its associated sections.
///
/// The SEH layout of the root's runtime decodes each table it references.
/// A table that no SEH layout describes is read as a `FuncInfo` table.
/// A table that is neither keeps its broad references as unverified evidence.
///
/// # Errors
/// Source read or relocation evaluation refusal of the whole material.
pub(super) fn scope_tables(
    material: &CoffMaterial<'_>,
    declaration: &CoffFunctionDeclaration,
    associated: &[SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<ScopeTables, CoffExtentError> {
    let mut tables = ScopeTables::default();
    let layout = runtime_layout(material, declaration.section, budget)?;
    let mut sources = vec![declaration.section];
    for &section in associated {
        if !is_debug_section(material, section, budget)? {
            sources.push(section);
        }
    }
    let mut named = BTreeSet::new();
    for source in sources {
        for record in material.section_relocations(source, budget)? {
            if !is_address_reference(&record) {
                continue;
            }
            let Some((section, start)) = destination_in(material, &record, associated, budget)?
            else {
                continue;
            };
            if named.insert((section.0, start)) {
                let table = Table { section, start };
                read_table(material, declaration, table, layout, &mut tables, budget)?;
            }
        }
    }
    Ok(tables)
}

/// Whether a section is a debug section, whose references never name exception entries.
fn is_debug_section(
    material: &CoffMaterial<'_>,
    section: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<bool, CoffExtentError> {
    Ok(material
        .section(section, budget)?
        .is_some_and(|view| view.name.starts_with(DEBUG_SECTION_PREFIX)))
}

/// The first SEH scope layout whose runtime symbol the root's relocations name.
fn runtime_layout(
    material: &CoffMaterial<'_>,
    section: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Option<ScopeLayout>, CoffExtentError> {
    for record in material.section_relocations(section, budget)? {
        let Some(symbol) = material.symbol(record.symbol_index(), budget)? else {
            continue;
        };
        if let Ok(layout) = ScopeLayout::from_runtime_symbol(symbol.name) {
            return Ok(Some(layout));
        }
    }
    Ok(None)
}

/// The associated-section table that a reference names, as its section and section offset.
fn destination_in(
    material: &CoffMaterial<'_>,
    record: &CoffRelocationRecord<'_>,
    associated: &[SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<Option<(SectionIndex, usize)>, CoffExtentError> {
    match material.relocation_target(record, budget) {
        Ok(CoffRelocationTarget::SectionOffset { section, offset })
            if associated.contains(&section) =>
        {
            let start = usize::try_from(offset.get()).unwrap_or(usize::MAX);
            Ok(Some((section, start)))
        }
        Err(CoffRelocationTargetError::Read(source_error)) => {
            Err(CoffExtentError::Source(source_error))
        }
        _ => Ok(None),
    }
}

/// Decodes one table from its start to the end of its section, and records the code addresses it names.
fn read_table(
    material: &CoffMaterial<'_>,
    declaration: &CoffFunctionDeclaration,
    table: Table,
    layout: Option<ScopeLayout>,
    tables: &mut ScopeTables,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffExtentError> {
    let Some(source) = material.section(table.section, budget)? else {
        return Ok(());
    };
    let CoffSectionBacking::Backed { bytes, .. } = source.backing else {
        return Ok(());
    };
    let fields = field_map(material, declaration, table, budget)?;
    let entries = match layout {
        Some(layout) => {
            let Some(table_bytes) = bytes.get(table.start..) else {
                return Ok(());
            };
            seh_entries(table, layout, table_bytes, &fields, budget)
        }
        None => funcinfo_entries(bytes, table, &fields, budget),
    };
    match entries {
        Ok(entries) => {
            tables.decoded.insert(table.section.0);
            tables.entries.extend(entries);
        }
        Err(TableError::NotATable) => {}
        Err(TableError::Stopped(stop)) => return Err(CoffReadError::from(stop).into()),
        Err(TableError::Undecoded(source)) => {
            tables.causes.push(CoffExtentCause::UndecodedScopeTable {
                source: table.section,
                table: CoffSectionOffset::new(u32::try_from(table.start).unwrap_or(u32::MAX)),
                cause: source,
            });
        }
    }
    Ok(())
}

/// Why a table yields no entries: it is not of the layout asked for, or its layout does not decode.
enum TableError {
    /// The bytes are not a table of the layout, such as a `FuncInfo` signature that is not there.
    NotATable,
    /// The pass stopped before the table was decoded to its end.
    Stopped(PassStop),
    /// The table of the layout does not decode, with the decoder refusal that says why.
    Undecoded(UndecodedTable),
}

/// The declaring-section entries of an SEH table: the filter and handler fields of its records.
fn seh_entries(
    table: Table,
    layout: ScopeLayout,
    table_bytes: &[u8],
    fields: &BTreeMap<usize, Field>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<CoffSectionOffset>, TableError> {
    let (header, count) = match layout {
        ScopeLayout::Seh3 => {
            let records = decode_seh3_scope_records(table_bytes)
                .map_err(|error| TableError::Undecoded(UndecodedTable::Seh3(error)))?;
            (0, records.len())
        }
        ScopeLayout::Seh4 => {
            let count = seh4_scope_record_count(table_bytes)
                .map_err(|error| TableError::Undecoded(UndecodedTable::Seh4(error)))?;
            (
                SEH4_HEADER_BYTES,
                usize::try_from(count).map_err(|_| {
                    TableError::Undecoded(UndecodedTable::Seh4RecordCount { count })
                })?,
            )
        }
    };
    let mut entries = BTreeSet::new();
    for position in 0..count {
        budget.checkpoint().map_err(TableError::Stopped)?;
        for word in [SEH_FILTER_WORD, SEH_HANDLER_WORD] {
            let field = table.start
                + header
                + position * SEH_SCOPE_RECORD_BYTES
                + word * MSVC_X86_POINTER_BYTES;
            if let Some(Field::Root(offset)) = fields.get(&field) {
                entries.insert(*offset);
            }
        }
    }
    Ok(entries)
}

/// The declaring-section entries of a `FuncInfo` table: its unwind actions and its catch handler addresses.
fn funcinfo_entries(
    section_bytes: &[u8],
    table: Table,
    fields: &BTreeMap<usize, Field>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<CoffSectionOffset>, TableError> {
    let target = |at: usize| match fields.get(&at) {
        Some(Field::Within(within)) => Some(FuncInfoTarget::Local(*within)),
        Some(Field::Root(offset)) => Some(FuncInfoTarget::Remote(*offset)),
        None => None,
    };
    match funcinfo_code_targets(section_bytes, table.start, &target, budget) {
        Ok(code) => Ok(code.into_iter().collect()),
        Err(FuncInfoWalkError::Table(FuncInfoError::Signature { .. })) => {
            Err(TableError::NotATable)
        }
        Err(FuncInfoWalkError::Budget(stop)) => Err(TableError::Stopped(stop)),
        Err(FuncInfoWalkError::Table(error)) => Err(TableError::Undecoded(
            UndecodedTable::FuncInfo(Arc::new(error)),
        )),
    }
}

/// Every relocated address field of the table's section, keyed by its byte offset in that section.
fn field_map(
    material: &CoffMaterial<'_>,
    declaration: &CoffFunctionDeclaration,
    table: Table,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<usize, Field>, CoffExtentError> {
    let mut fields = BTreeMap::new();
    for record in material.section_relocations(table.section, budget)? {
        if !is_address_reference(&record) {
            continue;
        }
        let at =
            usize::try_from(record.raw.virtual_address.get(LittleEndian)).unwrap_or(usize::MAX);
        match material.relocation_target(&record, budget) {
            Ok(CoffRelocationTarget::SectionOffset { section, offset }) => {
                let value = usize::try_from(offset.get()).unwrap_or(usize::MAX);
                if section == table.section {
                    fields.insert(at, Field::Within(value));
                } else if section == declaration.section {
                    fields.insert(at, Field::Root(offset));
                }
            }
            Err(CoffRelocationTargetError::Read(source_error)) => {
                return Err(CoffExtentError::Source(source_error));
            }
            _ => {}
        }
    }
    Ok(fields)
}
