//! The MCP server over a real project: a client connected in memory lists the tools, calls them and follows the
//! tasks.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod attribution;
#[cfg(test)]
mod calls;
#[cfg(test)]
mod catalog;
#[cfg(test)]
mod decision_notice;
#[cfg(test)]
mod marking;
#[cfg(test)]
mod page_budget;
#[cfg(test)]
mod paged_responses;
#[cfg(test)]
mod support;
#[cfg(test)]
mod tasks;

#[cfg(test)]
mod transport;

#[cfg(test)]
mod response_budget;
