//! Names and intervals of the linear sweep.

/// Name of the built-in pass that disassembles a run of bytes linearly.
pub const LINEAR_DISASSEMBLY_PASS_NAME: &str = "linear-disassembly";

/// Entries a pass handles between two observations of its deadline.
///
/// One decode costs well under a microsecond, so a thousand entries keep the overrun of a spent budget to a
/// fraction of a millisecond while the clock is read rarely.
pub(crate) const DEADLINE_CHECK_INTERVAL: u64 = 1024;
