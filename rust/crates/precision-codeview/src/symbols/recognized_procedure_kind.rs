use ms_codeview::syms::SymKind;

use super::constants::ADDITIONAL_PROCEDURE_KINDS;
use super::historical_procedure_kind::is_historical_procedure;

pub(crate) fn is_recognized_procedure(kind: SymKind) -> bool {
    kind.is_proc()
        || is_historical_procedure(kind)
        || ADDITIONAL_PROCEDURE_KINDS.contains(&kind)
        || matches!(
            kind,
            SymKind::S_LPROCIA64
                | SymKind::S_GPROCIA64
                | SymKind::S_GMANPROC
                | SymKind::S_LMANPROC
                | SymKind::S_LPROCMIPS_ID
                | SymKind::S_GPROCMIPS_ID
                | SymKind::S_LPROCIA64_ID
                | SymKind::S_GPROCIA64_ID
        )
}
