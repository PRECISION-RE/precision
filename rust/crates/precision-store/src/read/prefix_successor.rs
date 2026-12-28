/// Resumption state whose backing can be reused after the engine seeks.
pub trait PrefixSuccessorQuery {
    /// The previous physical key, or None to start at the prefix.
    fn previous_key(&self) -> Option<&[u8]>;

    /// Receives the complete borrowed key and value in the native read.
    fn found(&mut self, key: &[u8], value: &[u8]);
}
