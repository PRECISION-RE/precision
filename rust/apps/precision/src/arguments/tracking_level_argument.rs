use clap::ValueEnum;
use precision_attribution::TrackingLevel;

/// How much of the attribution record of a change the project keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum TrackingLevelArgument {
    /// The client, the author, the presence of a language model, the model and who took the decision.
    Complete,
    /// The client and who took the decision.
    Reduced,
    /// The client only.
    Minimal,
}

impl From<TrackingLevelArgument> for TrackingLevel {
    fn from(argument: TrackingLevelArgument) -> Self {
        match argument {
            TrackingLevelArgument::Complete => Self::Complete,
            TrackingLevelArgument::Reduced => Self::Reduced,
            TrackingLevelArgument::Minimal => Self::Minimal,
        }
    }
}
