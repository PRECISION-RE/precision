use precision_binary_model::VirtualAddress;
use precision_cpp::ExceptionState;

/// One try block entry with the handler array that it names.
#[derive(Debug, Clone)]
pub(crate) struct TryRecord {
    /// Address of the entry.
    pub(crate) descriptor: VirtualAddress,
    /// Inclusive first protected state.
    pub(crate) low: ExceptionState,
    /// Inclusive last protected state.
    pub(crate) high: ExceptionState,
    /// Highest catch state.
    pub(crate) catch_high: ExceptionState,
    /// Address of the handler array pointer field.
    pub(crate) handler_array_field: VirtualAddress,
    /// Number of catch handlers of the try block, which the handler array pointer names.
    pub(crate) catch_count: u32,
}
