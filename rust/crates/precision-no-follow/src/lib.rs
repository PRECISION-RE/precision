//! Files and folders below a folder the user named, reached without following a link.
//!
//! The folder itself is the user's: a link that leads to it is followed.
//! Everything below it may have come from somebody else, by a clone or a pull.
//! A link there is refused, whatever its kind: a symbolic link, a junction, a mount point.
//!
//! A read is made on a handle opened without following.
//! A write holds the folders above its file for as long as it lasts.
//! On Windows nothing can put a link in the place of a held folder.
//! On other systems the look is as old as the call that made it.

#![forbid(unsafe_code)]

#[cfg(windows)]
mod constants;
mod error;
mod folder;
mod held;
mod identity;
mod look;
mod platform;
mod reader;

pub use error::{LinkRefused, LookError};
pub use folder::Folder;
pub use held::{Held, hold, hold_for_writing};
pub use identity::{same_entry, same_folder};
pub use look::{look, look_below, open, open_file};
pub use reader::Reader;
