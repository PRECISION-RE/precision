//! What the repositories that hold a folder track of it.
//!
//! An entry of an index or of a tree is the folder when the file system reads it as the folder.
//! Spellings differ by case, by a short name or by characters a file system leaves out, and those of one system are
//! not those of another, so the file system is asked rather than the names compared.

mod disk_name;
mod found;
mod judged;
mod levels;
mod tracked_paths;
