/// What the loader lets a program do with the memory of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SectionPermissions {
    readable: bool,
    writable: bool,
    executable: bool,
}

#[bon::bon]
impl SectionPermissions {
    /// Permissions with the three rights given.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn new(readable: bool, writable: bool, executable: bool) -> Self {
        Self {
            readable,
            writable,
            executable,
        }
    }

    /// Whether the section can be read.
    #[must_use]
    pub const fn readable(self) -> bool {
        self.readable
    }

    /// Whether the section can be written.
    #[must_use]
    pub const fn writable(self) -> bool {
        self.writable
    }

    /// Whether the section can be executed.
    #[must_use]
    pub const fn executable(self) -> bool {
        self.executable
    }
}
