/// Completion of a projection whose protocol held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    /// The checked traversal and all delivered callbacks completed.
    Completed,
    /// The callback stopped the projection before it completed.
    Stopped,
}

impl From<std::ops::ControlFlow<()>> for Projection {
    fn from(flow: std::ops::ControlFlow<()>) -> Self {
        match flow {
            std::ops::ControlFlow::Continue(()) => Self::Completed,
            std::ops::ControlFlow::Break(()) => Self::Stopped,
        }
    }
}

impl From<Projection> for std::ops::ControlFlow<()> {
    fn from(projected: Projection) -> Self {
        match projected {
            Projection::Completed => Self::Continue(()),
            Projection::Stopped => Self::Break(()),
        }
    }
}
