/// Position in one address space, convertible to and from a 64-bit value.
pub trait Address: Copy + Ord {
    /// Position as a 64-bit value.
    fn to_u64(self) -> u64;

    /// Position from a 64-bit value, `None` when the address space cannot hold it.
    fn from_u64(value: u64) -> Option<Self>;
}
