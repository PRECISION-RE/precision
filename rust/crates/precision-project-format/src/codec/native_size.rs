/// A workspace size as a native length, saturated where the target's addresses are narrower.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the comparison bounds the value by the native maximum"
)]
pub(in crate::codec) const fn native_size(bytes: u64) -> usize {
    if bytes > usize::MAX as u64 {
        usize::MAX
    } else {
        bytes as usize
    }
}
