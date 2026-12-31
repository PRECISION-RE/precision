/// The length a file announces for the input it holds, and the bound its bytes count against.
#[derive(Debug, Clone, Copy)]
pub(super) struct AnnouncedSize {
    /// The length the file states before it is read.
    pub(super) length: u64,
    /// The `input-size` bound of the run.
    pub(super) limit: u64,
}
