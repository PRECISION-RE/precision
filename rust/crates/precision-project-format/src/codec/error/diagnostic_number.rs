use std::fmt;

/// Stores a diagnostic number without imposing its alignment on the enclosing error.
#[repr(C, packed(8))]
#[derive(Clone, Copy)]
pub struct DiagnosticNumber<T: Copy>(T);

impl<T: Copy> DiagnosticNumber<T> {
    /// Returns the original value by copy.
    #[must_use]
    pub const fn get(self) -> T {
        self.0
    }
}

impl<T: Copy> From<T> for DiagnosticNumber<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T: Copy + fmt::Debug> fmt::Debug for DiagnosticNumber<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.get(), out)
    }
}

impl<T: Copy + fmt::Display> fmt::Display for DiagnosticNumber<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.get(), out)
    }
}

impl<T: Copy + PartialEq> PartialEq for DiagnosticNumber<T> {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

const _: () = {
    assert!(align_of::<DiagnosticNumber<u128>>() <= 8);
    assert!(align_of::<DiagnosticNumber<serde_content::Number>>() <= 8);
};
