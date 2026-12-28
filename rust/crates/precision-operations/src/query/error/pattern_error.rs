use precision_resource_bounds::ResourceBound;
use thiserror::Error;

/// Why a name pattern is refused.
#[derive(Debug, Error)]
pub enum PatternError {
    /// The pattern is not a regular expression.
    #[error("the pattern is not a regular expression")]
    Syntax(#[source] Box<regex_syntax::Error>),
    /// The pattern nests deeper than the bound admits.
    #[error("the pattern nests beyond {bound} of {limit} levels")]
    TooDeep {
        /// The bound reached.
        bound: ResourceBound,
        /// Its configured limit.
        limit: u64,
    },
    /// The compiled pattern is larger than the bound admits.
    #[error("the compiled pattern exceeds {bound} of {limit} bytes")]
    TooLarge {
        /// The bound reached.
        bound: ResourceBound,
        /// Its configured limit.
        limit: u64,
    },
    /// The engine refused the parsed pattern for another cause.
    #[error("the pattern cannot be compiled")]
    Build(#[source] Box<regex_automata::meta::BuildError>),
    /// The compiled pattern cannot be simulated over a long text.
    #[error("the pattern cannot be simulated")]
    Simulation(#[source] Box<regex_automata::nfa::thompson::BuildError>),
}
