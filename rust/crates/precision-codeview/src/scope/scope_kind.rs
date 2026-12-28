use ms_codeview::syms::SymKind;

use super::constants::HISTORICAL_BLOCK_KINDS;
use crate::symbols::{
    item_id_procedure_kind::is_item_id_procedure,
    recognized_procedure_kind::is_recognized_procedure,
};

pub(super) fn starts_scope(kind: SymKind) -> bool {
    kind.starts_scope()
        || kind == SymKind::S_WITH32
        || is_recognized_procedure(kind)
        || HISTORICAL_BLOCK_KINDS.contains(&kind)
}

pub(super) fn compatible_end(begin: SymKind, end: SymKind) -> bool {
    match end {
        SymKind::S_PROC_ID_END => is_item_id_procedure(begin),
        SymKind::S_INLINESITE_END => {
            matches!(begin, SymKind::S_INLINESITE | SymKind::S_INLINESITE2)
        }
        SymKind::S_END => !matches!(begin, SymKind::S_INLINESITE | SymKind::S_INLINESITE2),
        _ => false,
    }
}
