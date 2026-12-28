use precision_binary_model::VirtualAddress;

/// What an export stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExportTarget {
    /// Code or data at an address of the image.
    Address(VirtualAddress),
    /// A symbol of another module, written `module.symbol` or `module.#ordinal`.
    Forwarder(String),
}
