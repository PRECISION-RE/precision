use precision_binary_model::VirtualAddress;
use precision_cpp::ExceptionState;

/// One unwind map entry: its state, the state it leads to, and the field that holds its action pointer.
#[derive(Debug, Clone)]
pub(crate) struct UnwindRecord {
    /// Address of the entry.
    pub(crate) descriptor: VirtualAddress,
    /// Index of the entry, which is the state it unwinds from.
    pub(crate) state: ExceptionState,
    /// State that the entry unwinds to.
    pub(crate) to_state: ExceptionState,
    /// Address of the action pointer field.
    pub(crate) action_field: VirtualAddress,
}
