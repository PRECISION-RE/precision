//! Named cut points and the hooks that interrupt or abort a run when it reaches one.
//!
//! The crates that write project state name the points where a crash would be hardest to recover from. Behind
//! their `fault-injection` features they consult a [`CutHook`] at each point. A test installs [`CutAt`] to stop an
//! operation right there, as a crash does, and reopens the project to check the recovery; the binary installs
//! [`AbortAt`] to kill the process at the point named on its command line.

#![forbid(unsafe_code)]

mod abort_at;
mod cut_at;
mod cut_hook;
mod cut_interrupt;
mod cut_point;
mod no_cuts;

pub use abort_at::AbortAt;
pub use cut_at::CutAt;
pub use cut_hook::CutHook;
pub use cut_interrupt::CutInterrupt;
pub use cut_point::CutPoint;
pub use no_cuts::NoCuts;
