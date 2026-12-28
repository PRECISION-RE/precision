use bon::Builder;
use object::SymbolIndex;
use object::read::coff::{CoffFile, CoffHeader, Symbol};
use precision_binary_model::FileOffset;
use precision_pass_host::PassBudget;

use super::{CoffSymbolRecord, name::read_name};
use crate::CoffReadError;
use crate::material::ObjectFile;

/// Checked cursor retaining physical symbol indices across complete auxiliary spans.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffSymbolRecords<'object, 'data> {
    file: &'object ObjectFile<'data>,
    bytes: &'data [u8],
    #[builder(default = SymbolIndex(0))]
    index: SymbolIndex,
}

impl<'data> CoffSymbolRecords<'_, 'data> {
    /// Read one complete primary record, excluding every auxiliary record as a symbol.
    ///
    /// # Errors
    /// Exact malformed symbol/name/auxiliary span or original pass refusal.
    pub fn next_record(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffSymbolRecord<'data>>, CoffReadError> {
        budget.checkpoint()?;
        let record_and_next = match self.file {
            ObjectFile::Ordinary(file) => read_record(file, self.bytes, self.index, budget),
            ObjectFile::Big(file) => read_record(file, self.bytes, self.index, budget),
        }?;
        if let Some((record, next)) = record_and_next {
            self.index = next;
            Ok(Some(record))
        } else {
            Ok(None)
        }
    }
}

fn read_record<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
    bytes: &'data [u8],
    index: SymbolIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Option<(CoffSymbolRecord<'data>, SymbolIndex)>, CoffReadError> {
    let table = file.coff_symbol_table();
    if index.0 == table.len() {
        return Ok(None);
    }
    let symbol = super::read_primary_symbol(file, index, budget)?;
    let auxiliary = symbol.number_of_aux_symbols();
    let next = index
        .0
        .checked_add(1)
        .and_then(|i| i.checked_add(usize::from(auxiliary)))
        .filter(|next| *next <= table.len())
        .ok_or(CoffReadError::AuxiliarySpan {
            index,
            auxiliary,
            records: table.len(),
        })?;
    let record_size = size_of::<Header::SymbolBytes>();
    let start = usize::try_from(file.coff_header().pointer_to_symbol_table())
        .ok()
        .and_then(|offset| {
            index
                .0
                .checked_mul(record_size)
                .and_then(|i| offset.checked_add(i))
        })
        .ok_or(CoffReadError::SymbolSpanOverflow { index })?;
    let primary_end = start
        .checked_add(record_size)
        .ok_or(CoffReadError::SymbolSpanOverflow { index })?;
    let end = usize::from(auxiliary)
        .checked_mul(record_size)
        .and_then(|length| primary_end.checked_add(length))
        .ok_or(CoffReadError::SymbolSpanOverflow { index })?;
    let raw_record = bytes
        .get(start..primary_end)
        .ok_or(CoffReadError::SymbolSpanUnbacked { index })?;
    let auxiliary_records = bytes
        .get(primary_end..end)
        .ok_or(CoffReadError::SymbolSpanUnbacked { index })?;
    let (name, name_origin) = read_name::<Header>(symbol, table, index)?;
    budget.charge::<CoffSymbolRecord<'data>>(0)?;
    let file_offset = u64::try_from(start)
        .map(FileOffset::new)
        .map_err(|_| CoffReadError::SymbolSpanOverflow { index })?;
    Ok(Some((
        CoffSymbolRecord::builder()
            .index(index)
            .file_offset(file_offset)
            .raw_record(raw_record)
            .name(name)
            .name_origin(name_origin)
            .section_number(symbol.section_number())
            .value(symbol.value())
            .storage_class(symbol.storage_class())
            .symbol_type(symbol.typ())
            .auxiliary_records(auxiliary_records)
            .build(),
        SymbolIndex(next),
    )))
}
