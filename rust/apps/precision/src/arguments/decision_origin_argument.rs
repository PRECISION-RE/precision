use clap::ValueEnum;
use precision_attribution::DecisionOrigin;

/// Who takes the decisions this process makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum DecisionOriginArgument {
    /// A human takes the decisions.
    Human,
    /// A language model takes the decisions.
    Llm,
}

impl From<DecisionOriginArgument> for DecisionOrigin {
    fn from(argument: DecisionOriginArgument) -> Self {
        match argument {
            DecisionOriginArgument::Human => Self::Human,
            DecisionOriginArgument::Llm => Self::Llm,
        }
    }
}
