/// A buffer of bytes written at chosen offsets in little-endian order, the way the tables of an image are laid out.
#[derive(Debug, Clone, Default)]
pub(crate) struct Blob {
    bytes: Vec<u8>,
}

impl Blob {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Writes `value` as 16 bits at `offset`.
    pub(crate) fn word(&mut self, offset: usize, value: u16) -> &mut Self {
        self.bytes_at(offset, &value.to_le_bytes())
    }

    /// Writes `value` as 32 bits at `offset`.
    pub(crate) fn dword(&mut self, offset: usize, value: u32) -> &mut Self {
        self.bytes_at(offset, &value.to_le_bytes())
    }

    /// Writes `text` and a terminating zero at `offset`.
    pub(crate) fn text(&mut self, offset: usize, text: &str) -> &mut Self {
        self.bytes_at(offset, text.as_bytes());
        self.bytes_at(offset + text.len(), &[0])
    }

    /// Writes `bytes` at `offset`, extending the buffer with zeros as needed.
    pub(crate) fn bytes_at(&mut self, offset: usize, bytes: &[u8]) -> &mut Self {
        let end = offset + bytes.len();
        if self.bytes.len() < end {
            self.bytes.resize(end, 0);
        }
        if let Some(target) = self.bytes.get_mut(offset..end) {
            target.copy_from_slice(bytes);
        }
        self
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }
}
