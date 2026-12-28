//! Changes of a file of the tree that keep what they take the place of until it is judged.

#[cfg(unix)]
mod attributes;
mod change;
mod displaced;
mod file_change;
mod judge;
mod rename;
mod replace;
mod set_aside;

pub use change::{
    change_file_over, change_file_preserving, read_held_file, read_recovered_file, settle_set_aside,
};
pub use file_change::FileChange;
