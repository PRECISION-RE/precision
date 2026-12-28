use ms_codeview::syms::SymKind;

// Microsoft cvinfo.h historical thunk, block and with scope starts.
pub(super) const HISTORICAL_BLOCK_KINDS: [SymKind; 6] = [
    SymKind(0x0106),
    SymKind(0x0107),
    SymKind(0x0108),
    SymKind(0x0206),
    SymKind(0x0207),
    SymKind(0x0208),
];
