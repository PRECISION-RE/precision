use super::argument_kind::ArgumentKind;

/// How many values a command line argument takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cardinality {
    /// Exactly one value; left out, the argument has the default of its type.
    Single,
    /// At most one value; left out, the argument is absent, which is not the default of its type.
    Optional,
    /// Any number of values.
    Repeated,
    /// Any number of values keyed by the given kind.
    Map {
        /// Kind of the keys.
        key: ArgumentKind,
    },
}
