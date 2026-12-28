mod x86_register32;
mod x86_segment_register;

pub use x86_register32::X86Register32;
pub use x86_segment_register::X86SegmentRegister;

mod constants;
mod error;
mod x86_register;
mod x86_register_index;

pub use error::RegisterIndexError;
pub use x86_register::X86Register;
pub use x86_register_index::X86RegisterIndex;
