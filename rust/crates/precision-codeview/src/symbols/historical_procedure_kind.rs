use super::constants::HISTORICAL_PROCEDURE_KINDS;
use ms_codeview::syms::SymKind;

pub(crate) fn is_historical_procedure(kind: SymKind) -> bool {
    HISTORICAL_PROCEDURE_KINDS.contains(&kind)
}
