use std::fmt;

/// Depth and canonicality used while replaying the original source.
#[doc(hidden)]
pub trait StoredFieldsContext: fmt::Debug + Copy {
    /// Member depth in the original document.
    fn depth(self) -> usize;

    /// Whether this view was produced by canonical comparison.
    fn is_canonical(self) -> bool;

    /// The members of a verified document root.
    fn canonical_root() -> Self;
}

/// The physical depth and canonicality of the same borrowed member view.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct StoredMemberContext(usize);

impl StoredMemberContext {
    const CANONICAL_BIT: usize = usize::MAX ^ isize::MAX as usize;

    pub(super) const fn new(depth: usize, canonical: bool) -> Self {
        // Each level of the source uses an opening delimiter in a slice.
        // The slice length uses at most isize::MAX, leaving its high bit free.
        assert!(
            depth < Self::CANONICAL_BIT,
            "stored member depth must fit a source slice"
        );
        let flag = if canonical { Self::CANONICAL_BIT } else { 0 };
        Self(depth | flag)
    }

    pub(super) const fn depth(self) -> usize {
        self.0 & !Self::CANONICAL_BIT
    }

    pub(super) const fn is_canonical(self) -> bool {
        self.0 & Self::CANONICAL_BIT != 0
    }
}

impl StoredFieldsContext for StoredMemberContext {
    fn depth(self) -> usize {
        self.depth()
    }

    fn is_canonical(self) -> bool {
        self.is_canonical()
    }

    fn canonical_root() -> Self {
        Self::new(1, true)
    }
}

/// Coordinates for members of a verified document root.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct RootStoredMemberContext;

impl StoredFieldsContext for RootStoredMemberContext {
    fn depth(self) -> usize {
        1
    }

    fn is_canonical(self) -> bool {
        true
    }

    fn canonical_root() -> Self {
        Self
    }
}

impl fmt::Debug for StoredMemberContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredMemberContext")
            .field("depth", &self.depth())
            .field("canonical", &self.is_canonical())
            .finish()
    }
}

const _: () = assert!(size_of::<StoredMemberContext>() == size_of::<usize>());
