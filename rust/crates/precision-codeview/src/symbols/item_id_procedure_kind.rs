use ms_codeview::syms::SymKind;

pub(crate) fn is_item_id_procedure(kind: SymKind) -> bool {
    matches!(
        kind,
        SymKind::S_GPROC32_ID
            | SymKind::S_LPROC32_ID
            | SymKind::S_LPROC32_DPC_ID
            | SymKind::S_LPROCMIPS_ID
            | SymKind::S_GPROCMIPS_ID
            | SymKind::S_LPROCIA64_ID
            | SymKind::S_GPROCIA64_ID
    )
}
