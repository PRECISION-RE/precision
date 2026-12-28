//! Text written so that every character of it is seen.
//!
//! A surface that shows the text of a program, of a record or of a message writes it through this crate: no
//! character of it then hides, reorders what is around it or drives a terminal.

#![forbid(unsafe_code)]

mod constants;
mod visible;

pub use constants::{ESCAPE_CLOSE, ESCAPE_OPEN};
pub use visible::{visible, visible_on_one_line};
