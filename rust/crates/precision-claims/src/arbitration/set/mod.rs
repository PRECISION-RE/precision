#[cfg(test)]
mod represented_tests;
mod scoped_set_member;
mod scoped_set_members;
mod scoped_set_resolution;
mod set_member;
mod set_member_projection;
mod set_member_view;
mod set_resolution;
mod set_value;
mod set_value_projection;
mod set_value_view;

pub use set_member::SetMember;
pub use set_member_view::SetMemberView;
pub use set_value::SetValue;
pub use set_value_view::SetValueView;

pub(super) use scoped_set_member::ScopedSetMember;
pub(super) use scoped_set_members::ScopedSetMembers;
pub(super) use scoped_set_resolution::ScopedSetResolution;
pub(super) use set_resolution::{SetResolution, resolve_set};
