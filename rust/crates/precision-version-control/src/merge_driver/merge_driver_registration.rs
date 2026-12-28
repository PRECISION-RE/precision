/// What the registration of the merge driver did to the configuration of the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeDriverRegistration {
    /// The repository had no merge driver entry, and the entry was written.
    Registered,
    /// The entry already names the current command.
    Current,
    /// The entry was Precision's own and named another command, and it was rewritten.
    Refreshed {
        /// The driver the entry named before.
        previous: String,
    },
    /// The entry is not Precision's, so it is kept as it is.
    Customised {
        /// The driver the entry names.
        driver: String,
    },
}
