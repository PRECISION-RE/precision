/// Operation used to consume a completely acquired intermediate value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferedConsumption {
    /// Consumes acquired content as an owned intermediate value.
    Owned,
    /// Borrows acquired content for a replayable model candidate.
    Referenced,
}
