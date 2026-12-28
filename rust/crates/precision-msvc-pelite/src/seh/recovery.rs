use crate::reader::{ImageReader, RecordSource, declared_structure_refusal};
use precision_binary_model::VirtualAddress;
use precision_loader::{LoadedImage, Machine};
use precision_msvc::{
    SEH_SCOPE_RECORD_WORDS, SEH4_COOKIE_WORDS, SEH4_TOPMOST_TRY_LEVEL, Seh4CookieOffsets,
    Seh4RecordError, Seh4ScopeRequest, Seh4ScopeTable, SehRecoveryError, SehScopeError,
    SehScopeRecord, decode_seh4_scope_record,
};
use precision_pass_host::PassBudget;
use std::collections::{BTreeMap, BTreeSet};

/// Read the SEH4 header and records reached from explicit states and their ancestry.
///
/// # Errors
/// Machine other than I386, or mapping, enclosing-order, address or declared-structure refusal of this table.
/// Other bounds and the deadline stop the pass.
pub fn recover_seh4_scope_table(
    image: &LoadedImage,
    bytes: &[u8],
    request: &Seh4ScopeRequest<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Seh4ScopeTable, SehRecoveryError> {
    budget.checkpoint()?;
    match image.machine() {
        Machine::I386 => {}
        Machine::Other(machine) => {
            return Err(SehScopeError::UnsupportedMachine { machine }.into());
        }
    }
    let reader = ImageReader::builder().image(image).bytes(bytes).build();
    budget.charge::<Seh4ScopeTable>(0)?;
    if let Some(cause) = declared_structure_refusal(
        budget,
        request.descriptor,
        size_of::<[u32; SEH4_COOKIE_WORDS]>() as u64,
    )? {
        return Err(cause.into());
    }
    let [gs_cookie, gs_cookie_xor, eh_cookie, eh_cookie_xor] = reader
        .read::<[u32; SEH4_COOKIE_WORDS]>(request.descriptor)?
        .map(|word| u32::from_le(word).cast_signed());
    let cookies = Seh4CookieOffsets::builder()
        .gs_cookie(gs_cookie)
        .gs_cookie_xor(gs_cookie_xor)
        .eh_cookie(eh_cookie)
        .eh_cookie_xor(eh_cookie_xor)
        .build();
    let mut observed = BTreeSet::new();
    let mut records = BTreeMap::new();
    for &state in request.observed_states {
        budget.checkpoint()?;
        if !observed.contains(&state) {
            budget.charge::<u32>(size_of::<u32>())?;
            observed.insert(state);
        }
        let mut index = state;
        while !records.contains_key(&index) {
            budget.checkpoint()?;
            let record = read_record(&reader, request.descriptor, index, budget)?;
            let enclosing = record.enclosing_level;
            budget.charge::<SehScopeRecord>(size_of::<SehScopeRecord>())?;
            records.insert(index, record);
            if enclosing == SEH4_TOPMOST_TRY_LEVEL {
                break;
            }
            index = u32::try_from(enclosing).map_err(|_| SehScopeError::InvalidEnclosingLevel {
                descriptor: request.descriptor,
                index,
                level: enclosing,
            })?;
        }
    }
    Ok(Seh4ScopeTable::builder()
        .descriptor(request.descriptor)
        .cookies(cookies)
        .observed_states(observed.into_iter().collect())
        .records(records.into_values().collect())
        .build())
}

fn read_record(
    reader: &ImageReader<'_>,
    descriptor: VirtualAddress,
    index: u32,
    budget: &PassBudget<'_>,
) -> Result<SehScopeRecord, SehRecoveryError> {
    let header_bytes = size_of::<[u32; SEH4_COOKIE_WORDS]>() as u64;
    let record_bytes = size_of::<[u32; SEH_SCOPE_RECORD_WORDS]>() as u64;
    let declared_bytes = header_bytes + (u64::from(index) + 1) * record_bytes;
    if let Some(cause) = declared_structure_refusal(budget, descriptor, declared_bytes)? {
        return Err(cause.into());
    }
    let address = record_address(descriptor, index)?;
    let words = reader
        .read::<[u32; SEH_SCOPE_RECORD_WORDS]>(address)?
        .map(u32::from_le);
    let record = decode_seh4_scope_record(index, words).map_err(|refusal| match refusal {
        Seh4RecordError::WrongTerminal { index, level } => SehScopeError::InvalidEnclosingLevel {
            descriptor,
            index,
            level,
        },
        Seh4RecordError::EnclosingOrder { index, enclosing } => SehScopeError::EnclosingOrder {
            descriptor,
            index,
            enclosing,
        },
    })?;
    let pointer = |word| {
        if word == 0 {
            None
        } else {
            Some(VirtualAddress::new(u64::from(word)))
        }
    };
    Ok(SehScopeRecord::builder()
        .index(index)
        .enclosing_level(record.enclosing_level)
        .maybe_filter(pointer(record.filter))
        .maybe_handler(pointer(record.handler))
        .build())
}

fn record_address(descriptor: VirtualAddress, index: u32) -> Result<VirtualAddress, SehScopeError> {
    descriptor
        .get()
        .checked_add(size_of::<[u32; SEH4_COOKIE_WORDS]>() as u64)
        .and_then(|start| {
            start.checked_add(u64::from(index) * size_of::<[u32; SEH_SCOPE_RECORD_WORDS]>() as u64)
        })
        .map(VirtualAddress::new)
        .ok_or(SehScopeError::RecordAddressOverflow { descriptor, index })
}

#[cfg(test)]
mod tests {
    use super::record_address;
    use precision_binary_model::VirtualAddress;
    use precision_msvc::SehScopeError;

    #[test]
    fn indexed_scope_addresses_preserve_full_width_and_refuse_overflow() {
        assert_eq!(
            record_address(VirtualAddress::new(0), 0).unwrap(),
            VirtualAddress::new(16)
        );
        assert_eq!(
            record_address(VirtualAddress::new(0), u32::MAX).unwrap(),
            VirtualAddress::new(16 + u64::from(u32::MAX) * 12)
        );
        let descriptor = VirtualAddress::new(u64::MAX - 16);
        assert_eq!(
            record_address(descriptor, 0).unwrap(),
            VirtualAddress::new(u64::MAX)
        );
        assert!(
            matches!(record_address(descriptor, 1), Err(SehScopeError::RecordAddressOverflow { descriptor: original, index: 1 }) if original == descriptor)
        );
        assert!(record_address(VirtualAddress::new(u64::MAX), 0).is_err());
    }
}
