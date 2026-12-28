use std::ops::Range;

/// The already decoded opening token of an accepted JSON container.
#[derive(Debug)]
pub(in crate::codec::source) struct ContainerResume {
    pub(in crate::codec::source) span: Range<usize>,
    pub(in crate::codec::source) object: bool,
}
