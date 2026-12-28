/// What starts a pass run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassTrigger {
    /// A client asked for this pass.
    Requested,
    /// The program started the pass by itself, after a load or a change.
    Automatic,
}
