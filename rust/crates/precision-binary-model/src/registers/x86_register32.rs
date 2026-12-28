use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// General-purpose registers in the Win32 x86 execution model.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[wire(view = X86Register32View)]
#[wire_source(error = X86Register32SourceError, constructed, buffered_error = X86Register32BufferedSourceError)]
pub enum X86Register32 {
    /// Accumulator.
    Eax,
    /// Count register.
    Ecx,
    /// Data register.
    Edx,
    /// Base register.
    Ebx,
    /// Stack pointer.
    Esp,
    /// Frame pointer.
    Ebp,
    /// Source index.
    Esi,
    /// Destination index.
    Edi,
}

#[cfg(test)]
mod tests {
    use super::X86Register32;

    #[test]
    fn all_register_identities_round_trip_without_aliasing() {
        let registers = [
            X86Register32::Eax,
            X86Register32::Ecx,
            X86Register32::Edx,
            X86Register32::Ebx,
            X86Register32::Esp,
            X86Register32::Ebp,
            X86Register32::Esi,
            X86Register32::Edi,
        ];
        let encoded = registers.map(|register| serde_json::to_string(&register).unwrap());
        for (index, register) in registers.into_iter().enumerate() {
            assert_eq!(
                serde_json::from_str::<X86Register32>(&encoded[index]).unwrap(),
                register
            );
            assert!(!encoded[..index].contains(&encoded[index]));
        }
    }
}
