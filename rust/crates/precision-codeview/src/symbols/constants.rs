use ms_codeview::syms::SymKind;

// Microsoft cvinfo.h procedure layouts with 16-bit type indices.
pub(super) const HISTORICAL_PROCEDURE_KINDS: [SymKind; 6] = [
    SymKind(0x0104),
    SymKind(0x0105),
    SymKind(0x0204),
    SymKind(0x0205),
    SymKind(0x0300),
    SymKind(0x0301),
];

// Microsoft cvinfo.h procedure forms absent from the native procedure predicate.
pub(super) const ADDITIONAL_PROCEDURE_KINDS: [SymKind; 8] = [
    SymKind(0x1010),
    SymKind(0x1011),
    SymKind(0x1015),
    SymKind(0x1016),
    SymKind(0x101a),
    SymKind(0x101b),
    SymKind(0x1114),
    SymKind(0x1115),
];
