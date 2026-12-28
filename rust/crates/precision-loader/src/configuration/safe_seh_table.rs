use precision_binary_model::{RelativeVirtualAddress, VirtualAddress};

/// The table of safe exception handlers an image declares: the handlers an exception may be dispatched to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeSehTable {
    address: VirtualAddress,
    handlers: Vec<RelativeVirtualAddress>,
}

#[bon::bon]
impl SafeSehTable {
    /// The table at `address` holding `handlers`, relative addresses in the order the image lists them.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(address: VirtualAddress, handlers: Vec<RelativeVirtualAddress>) -> Self {
        Self { address, handlers }
    }

    /// Address of the table in the loaded image.
    #[must_use]
    pub const fn address(&self) -> VirtualAddress {
        self.address
    }

    /// The handlers, in the order of the table.
    #[must_use]
    pub fn handlers(&self) -> &[RelativeVirtualAddress] {
        &self.handlers
    }
}
