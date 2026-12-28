/// Which serialization of a value is running: a value holding an object is serialized once more for its members.
#[derive(Debug)]
pub(super) enum Pass<'pass> {
    /// The serialization that finds what the value is.
    First,
    /// A serialization that writes members of a struct.
    Struct {
        /// Name of the enclosing variant, if any.
        variant: Option<&'static str>,
        /// Field names the first serialization found.
        names: &'pass [&'static str],
        selection: Selection,
    },
    /// The serialization that writes the values of a map.
    Map {
        /// Member names the first serialization found.
        names: &'pass [String],
        order: MapOrder<'pass>,
    },
}

/// The fields of a struct one serialization writes.
#[derive(Debug, Clone, Copy)]
pub(super) enum Selection {
    /// Every field, as declared: the declaration follows the canonical order.
    Every,
    /// The one field at this position, with its value standing as stated.
    Only {
        position: usize,
        standing: super::standing::Standing,
    },
}

/// How the values of a map reach the canonical order.
#[derive(Debug)]
pub(super) enum MapOrder<'pass> {
    /// The keys come in canonical order, so each value is written as it comes.
    AsSerialized,
    /// Each value is written apart, to be placed once all are known.
    Apart {
        /// Whether the member at each position is dropped for a repeated name.
        dropped: &'pass [bool],
        /// Written value of the member at each position, empty for a dropped one.
        values: &'pass mut Vec<Vec<u8>>,
    },
}
