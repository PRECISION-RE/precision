/// Destination of canonical bytes, which takes every byte it is given.
pub(in crate::codec) trait CanonicalSink {
    /// Takes the next bytes of the canonical form.
    fn accept(&mut self, bytes: &[u8]);
}

impl CanonicalSink for Vec<u8> {
    fn accept(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}
