mod checked_number_text;
mod constants;
mod number_object;
mod number_text;
mod source_representation;

pub(in crate::codec) use constants::BUFFERED_RECURSION_LIMIT;
pub(super) use number_object::{
    buffered_number_root, buffered_number_workspace_bytes, checked_buffered_number_root,
};
pub(super) use source_representation::SourceRepresentation;
