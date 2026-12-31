//! Canonical JSON of a serializable value, written as the value is visited and without a tree of it.
//!
//! An object keeps only the names of its members while it is written.
//! A struct whose members are declared out of canonical order is serialized once for each of them.
//! A map whose keys come out of canonical order is the one case that buffers the written values of its members.

mod canonical_sink;
mod discard;
mod error;
mod map_values;
mod member_order;
mod number;
mod object;
mod pass;
mod sequence;
mod shape;
mod standing;
mod struct_fields;
mod value_serializer;
mod verification;
mod writer;

pub(in crate::codec) use verification::Verification;
pub(in crate::codec) use writer::{check_identity, write_canonical};

#[cfg(test)]
mod tests;
