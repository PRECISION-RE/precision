//! The source of the current instant, replaceable so that tests move time by hand.

#![forbid(unsafe_code)]

mod clock;
mod deadline;
mod manual_clock;
mod stepping_clock;
mod system_clock;

pub use clock::Clock;
pub use deadline::Deadline;
pub use manual_clock::ManualClock;
pub use stepping_clock::SteppingClock;
pub use system_clock::SystemClock;
