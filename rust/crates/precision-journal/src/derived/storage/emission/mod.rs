//! Original caller checkpoints across canonical record and identity emission.

mod canonical_emission_error;
mod checked_failure;
mod checkpoint_sink;
mod identity_hash;
mod length;

pub(crate) use canonical_emission_error::CanonicalEmissionError;
pub(crate) use checked_failure::checked_emission_failure;
pub(super) use checked_failure::checked_emission_failure_with;
pub(crate) use checkpoint_sink::{EMISSION_FRAME_BYTES, emit};
pub(super) use identity_hash::hash_canonical_row;
pub(in crate::derived) use identity_hash::{
    STORED_HASH_CHECKPOINT_BYTES, hash_passive_stored_bytes, hash_stored_bytes,
    passive_hash_workspace, prepare_reused_hash, reused_hash_setup_bytes, stored_hash_checkpoint,
    stored_hash_checkpoint_reply_bytes, stored_hash_checkpoint_with,
};
pub(crate) use identity_hash::{hash_value, hash_value_checked};
pub(in crate::derived) use length::length;
