//! Immutable producing-envelope insertion with original-account emission.

mod immutable_stage_error;
pub(in crate::derived::storage::editions) mod namespace;
mod production;
mod record;
mod record_id;
mod reserved_edition_write;
mod row;
mod source_rows;
mod value;

pub(super) use immutable_stage_error::ImmutableStageError;
pub(super) use production::stage_production;
pub(super) use reserved_edition_write::ReservedEditionWrite;
pub(super) use source_rows::RowStager;

#[cfg(test)]
mod tests;
