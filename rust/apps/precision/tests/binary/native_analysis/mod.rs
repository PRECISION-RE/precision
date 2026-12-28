//! Native lifecycle requirements driven through actual application processes.

mod cli;
#[cfg(feature = "mcp")]
mod mcp;
mod rebuild;
mod support;

mod response_budget;
