//! The instructions of a view: the union of the decodes of its streams, each from its start to its end.

mod instructions;
mod steps;
mod streams;

#[cfg(test)]
mod tests;

pub(super) use instructions::Instructions;
pub(super) use steps::Steps;
pub(super) use streams::Streams;
