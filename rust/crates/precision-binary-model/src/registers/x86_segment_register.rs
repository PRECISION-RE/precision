use serde::{Deserialize, Serialize};

/// Architectural segment-register identity, without a resolved segment base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum X86SegmentRegister {
    /// Code segment.
    Cs,
    /// Data segment.
    Ds,
    /// Stack segment.
    Ss,
    /// Extra data segment.
    Es,
    /// Additional segment FS.
    Fs,
    /// Additional segment GS.
    Gs,
}

#[cfg(test)]
mod tests {
    use super::X86SegmentRegister;

    #[test]
    fn segment_register_identities_round_trip_without_aliasing() {
        let registers = [
            X86SegmentRegister::Cs,
            X86SegmentRegister::Ds,
            X86SegmentRegister::Ss,
            X86SegmentRegister::Es,
            X86SegmentRegister::Fs,
            X86SegmentRegister::Gs,
        ];
        let encoded = registers.map(|register| serde_json::to_string(&register).unwrap());
        for (index, register) in registers.into_iter().enumerate() {
            assert_eq!(
                serde_json::from_str::<X86SegmentRegister>(&encoded[index]).unwrap(),
                register
            );
            assert!(!encoded[..index].contains(&encoded[index]));
        }
    }
}
