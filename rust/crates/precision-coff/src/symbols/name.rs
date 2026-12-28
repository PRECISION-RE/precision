use object::SymbolIndex;
use object::read::coff::{CoffHeader, Symbol, SymbolTable};

use super::CoffNameOrigin;
use crate::CoffReadError;

pub(super) fn read_name<'data, Header: CoffHeader>(
    symbol: &'data Header::Symbol,
    table: &SymbolTable<'data, &'data [u8], Header>,
    index: SymbolIndex,
) -> Result<(&'data [u8], CoffNameOrigin), CoffReadError> {
    let raw = symbol.raw_name();
    let marker = raw
        .get(..size_of::<u32>())
        .ok_or(CoffReadError::SymbolSpanUnbacked { index })?;
    if marker.iter().all(|byte| *byte == 0) {
        let offset = raw
            .get(size_of::<u32>()..)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or(CoffReadError::SymbolSpanUnbacked { index })?;
        if usize::try_from(offset)
            .ok()
            .is_none_or(|offset| offset < size_of::<u32>())
        {
            return Err(CoffReadError::Name { index, offset });
        }
        let name = table
            .strings()
            .get(offset)
            .map_err(|()| CoffReadError::Name { index, offset })?;
        Ok((name, CoffNameOrigin::StringTable { offset }))
    } else {
        let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
        let name = raw
            .get(..end)
            .ok_or(CoffReadError::SymbolSpanUnbacked { index })?;
        Ok((name, CoffNameOrigin::Inline))
    }
}
