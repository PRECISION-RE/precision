mod character_visitor;
mod checked_visitation;
mod collection_values;
mod error;
mod member_visitor;
mod node_visitor;
mod nonempty_values;
mod ordered_set_values;
mod primitive_values;
mod projection;
mod projection_checkpoint;
mod projection_outcome;
pub(crate) mod protocol_slot;
pub(crate) mod protocol_slot_resident;
pub(crate) mod protocol_slot_transfer;
mod reference_values;
mod represented_member_visitor;
mod represented_value;
pub(crate) mod root_protocol;
pub(crate) mod root_scope;
mod sequence_visitation;
mod tuple_values;
pub(crate) mod typed_failure_scope;
mod utf8_characters;
pub(crate) mod visitation_protocol;
mod wire_characters;
mod wire_node;
mod wire_object;
mod wire_sequence;
mod wire_text;
mod wire_value;

pub use character_visitor::CharacterVisitor;
pub use checked_visitation::{
    try_visit_characters, try_visit_elements, try_visit_elements_in, try_visit_members,
    try_visit_members_in, try_visit_represented_members, try_visit_represented_members_in,
    try_visit_text, try_visit_text_in,
};
pub use error::{ProjectionError, ProjectionVisitError};
pub use member_visitor::MemberVisitor;
pub use node_visitor::NodeVisitor;
pub use projection::{
    project, try_project, try_project_character_text_in, try_project_in, try_project_utf8_text_in,
    visit_child, visit_child_in,
};
pub(crate) use projection_checkpoint::projection_checkpoint_located;
pub use projection_checkpoint::{projection_checkpoint, projection_checkpoint_after};
pub use projection_outcome::Projection;
pub use represented_member_visitor::RepresentedMemberVisitor;
pub use represented_value::RepresentedValue;
pub use typed_failure_scope::{
    SelectedFailure, TypedFailureBoundaryError, TypedFailureCapture, select_failure,
    with_typed_failure_scope, with_typed_failure_state,
};
pub use wire_characters::WireCharacters;
pub use wire_node::WireNode;

mod omission;
pub use omission::{FieldOmission, omits_field, omits_field_in};
pub use wire_object::WireObject;
pub use wire_sequence::WireSequence;
pub use wire_text::WireText;
pub use wire_value::WireValue;
