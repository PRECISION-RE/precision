use bon::Builder;
use precision_binary_model::VirtualAddress;

/// The thread local storage directory of an image: the data every new thread starts with and the callbacks the
/// loader runs when a thread begins or ends.
///
/// Built with [`TlsDirectory::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct TlsDirectory {
    raw_data_start: VirtualAddress,
    raw_data_end: VirtualAddress,
    index_address: VirtualAddress,
    zero_fill_size: u32,
    characteristics: u32,
    callbacks: Vec<VirtualAddress>,
}

impl TlsDirectory {
    /// First address of the template every thread copies.
    #[must_use]
    pub const fn raw_data_start(&self) -> VirtualAddress {
        self.raw_data_start
    }

    /// Address after the last byte of the template.
    #[must_use]
    pub const fn raw_data_end(&self) -> VirtualAddress {
        self.raw_data_end
    }

    /// Address where the loader stores the TLS index of the image.
    #[must_use]
    pub const fn index_address(&self) -> VirtualAddress {
        self.index_address
    }

    /// Bytes of zeros added after the template in each thread.
    #[must_use]
    pub const fn zero_fill_size(&self) -> u32 {
        self.zero_fill_size
    }

    /// Characteristics word of the directory.
    #[must_use]
    pub const fn characteristics(&self) -> u32 {
        self.characteristics
    }

    /// Addresses of the callbacks, in the order the loader runs them.
    #[must_use]
    pub fn callbacks(&self) -> &[VirtualAddress] {
        &self.callbacks
    }
}
