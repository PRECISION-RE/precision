//! The operations over a real project: a git repository, a redb store and the connectors.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod analysis;
#[cfg(test)]
mod annotations;
#[cfg(test)]
mod claims;
#[cfg(test)]
mod history;
#[cfg(test)]
mod in_flight;
#[cfg(test)]
mod loaded_body;
#[cfg(test)]
mod loading;
#[cfg(test)]
mod project_state;
#[cfg(test)]
mod support;

#[cfg(test)]
mod conflicts;

#[cfg(test)]
mod conflict_support;
#[cfg(test)]
mod resolutions;
#[cfg(test)]
mod return_facts;

#[cfg(test)]
mod cache;
#[cfg(test)]
mod dependency_admission;
#[cfg(test)]
mod undo_choice;
#[cfg(test)]
mod undo_ownership;
