use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use regex_automata::Input;
use regex_automata::hybrid::dfa::DFA;
use regex_automata::meta::Regex;
use regex_automata::nfa::thompson::{self, WhichCaptures};
use regex_cursor::engines::pikevm::{self, PikeVM};

use super::PatternError;
use checked_text::CheckedText;

mod checked_text;
mod simulation_memory;

#[cfg(test)]
mod tests;

/// Bytes of one text read between two checks of the query's budget.
const BYTES_PER_CHECK: usize = 4096;

/// A regular expression over texts, compiled within the query bounds and matched in linear time.
///
/// A text longer than one check interval is read by a lazy automaton, so the budget covers its reading.
/// A text that automaton gives up is read by a simulation of the pattern, checked against the same budget.
/// A match is all that is asked, so no engine tracks a capture group: the memory of the simulation grows with
/// the states of the pattern only, and it is admitted within the pass memory.
#[derive(Debug, Clone)]
pub struct TextPattern {
    engine: Regex,
    stepped: DFA,
    simulated: PikeVM,
    simulation_bytes: usize,
}

impl TextPattern {
    /// Compiles `pattern` within the nesting, size and cache bounds of `bounds`.
    ///
    /// # Errors
    ///
    /// [`PatternError`] for a text that is no expression or one that exceeds a bound.
    pub fn compile(pattern: &str, bounds: &ResourceBounds) -> Result<Self, PatternError> {
        let depth = bounds.limit(ResourceBound::RecursionDepth);
        let size = bounds.limit(ResourceBound::QueryPatternSize);
        let cache = bounds.limit(ResourceBound::QueryPatternCache);
        let parsed = regex_syntax::ParserBuilder::new()
            .nest_limit(u32::try_from(depth).unwrap_or(u32::MAX))
            .build()
            .parse(pattern)
            .map_err(|cause| match &cause {
                regex_syntax::Error::Parse(parse)
                    if matches!(
                        parse.kind(),
                        regex_syntax::ast::ErrorKind::NestLimitExceeded(_)
                    ) =>
                {
                    PatternError::TooDeep {
                        bound: ResourceBound::RecursionDepth,
                        limit: depth,
                    }
                }
                _ => PatternError::Syntax(Box::new(cause)),
            })?;
        let capacity = |limit: u64| usize::try_from(limit).unwrap_or(usize::MAX);
        let too_large = || PatternError::TooLarge {
            bound: ResourceBound::QueryPatternSize,
            limit: size,
        };
        let engine = Regex::builder()
            .configure(
                Regex::config()
                    .which_captures(WhichCaptures::None)
                    .nfa_size_limit(Some(capacity(size)))
                    .onepass_size_limit(Some(capacity(cache)))
                    .hybrid_cache_capacity(capacity(cache))
                    .dfa_size_limit(Some(capacity(cache))),
            )
            .build_from_hir(&parsed)
            .map_err(|cause| {
                if cause.size_limit().is_some() {
                    too_large()
                } else {
                    PatternError::Build(Box::new(cause))
                }
            })?;
        let automaton = thompson::Compiler::new()
            .configure(
                thompson::Config::new()
                    .which_captures(WhichCaptures::None)
                    .nfa_size_limit(Some(capacity(size))),
            )
            .build_from_hir(&parsed)
            .map_err(|_| too_large())?;
        let simulated = pikevm::Builder::new()
            .build_from_nfa(automaton.clone())
            .map_err(|cause| PatternError::Simulation(Box::new(cause)))?;
        let stepped = DFA::builder()
            .configure(
                DFA::config()
                    .cache_capacity(capacity(cache))
                    .unicode_word_boundary(true),
            )
            .build_from_nfa(automaton)
            .map_err(|_| PatternError::TooLarge {
                bound: ResourceBound::QueryPatternCache,
                limit: cache,
            })?;
        Ok(Self {
            engine,
            stepped,
            simulation_bytes: simulation_memory::workspace(&simulated),
            simulated,
        })
    }

    /// Whether the pattern matches anywhere in `text`.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn matches(&self, text: &str, budget: &PassBudget<'_>) -> Result<bool, PassStop> {
        budget.checkpoint()?;
        if text.len() <= BYTES_PER_CHECK {
            return Ok(self.engine.is_match(text));
        }
        match self.step(text, budget)? {
            Some(found) => Ok(found),
            // The automaton cannot decide a Unicode word boundary next to other than ASCII.
            None => self.simulate(text, budget),
        }
    }

    /// The answer of the simulation, which reads the text piece by piece under `budget`.
    fn simulate(&self, text: &str, budget: &PassBudget<'_>) -> Result<bool, PassStop> {
        // The cache alone omits the stack of alternatives that grows while searching.
        budget.check_payload(self.simulation_bytes)?;
        let mut cache = pikevm::Cache::new(&self.simulated);
        let mut input = regex_cursor::Input::new(CheckedText::new(text, budget));
        let found = pikevm::is_match(&self.simulated, &mut cache, &mut input);
        // A search the budget cut short answers nothing.
        budget.checkpoint()?;
        Ok(found)
    }

    /// The answer of the lazy automaton, absent when it gives the text up.
    fn step(&self, text: &str, budget: &PassBudget<'_>) -> Result<Option<bool>, PassStop> {
        let mut cache = self.stepped.create_cache();
        let Ok(mut state) = self
            .stepped
            .start_state_forward(&mut cache, &Input::new(text))
        else {
            return Ok(None);
        };
        for chunk in text.as_bytes().chunks(BYTES_PER_CHECK) {
            budget.checkpoint()?;
            for &byte in chunk {
                let Ok(next) = self.stepped.next_state(&mut cache, state, byte) else {
                    return Ok(None);
                };
                state = next;
                if state.is_tagged() {
                    if state.is_match() {
                        return Ok(Some(true));
                    }
                    if state.is_dead() {
                        return Ok(Some(false));
                    }
                    if state.is_quit() {
                        return Ok(None);
                    }
                }
            }
        }
        Ok(self
            .stepped
            .next_eoi_state(&mut cache, state)
            .ok()
            .map(|last| last.is_match()))
    }
}
