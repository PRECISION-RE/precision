/// What one serialization of a value leaves to write.
#[derive(Debug)]
pub(super) enum Shape {
    /// Nothing: the whole value is written.
    Written,
    /// Nothing: the members a later serialization was asked for are written.
    Members,
    /// The members of an object declared by its fields.
    Struct {
        /// Name of the enum variant whose content the object is.
        variant: Option<&'static str>,
        /// Field names, in declaration order.
        names: Vec<&'static str>,
    },
    /// The members of an object declared by its keys.
    Map {
        /// Canonical member names of the keys, in serialization order.
        names: Vec<String>,
    },
}
