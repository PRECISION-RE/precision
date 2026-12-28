mod staged_tagged_source;
mod state_tagged_callbacks;
mod tag_acquisition;
mod tag_decoder;
mod tagged_walk;
pub use staged_tagged_source::{acquire_tagged_source, with_buffered_tagged_source};
pub use state_tagged_callbacks::{
    acquire_tagged_source_with_state_in, with_buffered_tagged_source_with_state_in,
};

mod buffered_container;
pub(super) use buffered_container::scoped_consumption_root_frame_bytes;
pub(super) use buffered_container::with_consumption_source_root;
pub(super) use buffered_container::with_consumption_source_root_in;
pub(super) use buffered_container::with_locally_acquired_source_root;
pub(super) use buffered_container::with_scoped_consumption_source_root;
mod filtered_source_object;
mod source_sequence_tail;

pub(super) use filtered_source_object::filtered_source_object_root;
pub(super) use source_sequence_tail::source_sequence_tail_root;
