//! Complete canonical read-partition comparison without owned observations.

mod comparison;

pub(in crate::derived) use comparison::ReadComparison;
