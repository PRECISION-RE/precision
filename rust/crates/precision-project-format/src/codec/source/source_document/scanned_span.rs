use std::ops::Range;

/// Coordinates held between a completed grammar scan and document construction.
pub(in crate::codec) trait ScannedSourceSpan: Sized {
    fn from_range(range: Range<usize>) -> Option<Self>;
    fn start(&self) -> usize;
    fn range(&self) -> Range<usize>;
}

impl ScannedSourceSpan for Range<usize> {
    fn from_range(range: Range<usize>) -> Option<Self> {
        Some(range)
    }

    fn start(&self) -> usize {
        self.start
    }

    fn range(&self) -> Range<usize> {
        self.clone()
    }
}

impl ScannedSourceSpan for (u16, u16) {
    fn from_range(range: Range<usize>) -> Option<Self> {
        Some((
            u16::try_from(range.start).ok()?,
            u16::try_from(range.end).ok()?,
        ))
    }

    fn start(&self) -> usize {
        usize::from(self.0)
    }

    fn range(&self) -> Range<usize> {
        self.start()..usize::from(self.1)
    }
}
