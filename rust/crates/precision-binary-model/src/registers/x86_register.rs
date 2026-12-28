use super::constants::{
    X86_FLOAT_REGISTER_BITS, X86_GENERAL_REGISTER_BITS, X86_MMX_REGISTER_BITS,
    X86_XMM_REGISTER_BITS,
};
use super::{X86Register32, X86RegisterIndex};
use crate::BitCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// IA-32 general-purpose, floating-point and SIMD register identities.
///
/// x87 indices identify the logical stack position at the described program point.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(tag = "bank", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = X86RegisterView)]
#[wire_source(error = X86RegisterSourceError, constructed, buffered_error = X86RegisterBufferedSourceError)]
pub enum X86Register {
    /// A general-purpose register.
    General {
        /// Full 32-bit register identity.
        register: X86Register32,
    },
    /// Logical x87 floating-point stack register.
    FloatingPoint {
        /// Logical stack index.
        index: X86RegisterIndex,
    },
    /// Packed MMX register.
    Mmx {
        /// MMX bank index.
        index: X86RegisterIndex,
    },
    /// SSE XMM register.
    Xmm {
        /// XMM bank index.
        index: X86RegisterIndex,
    },
}
impl X86Register {
    /// Architectural width of the register.
    #[must_use]
    pub const fn width(self) -> BitCount {
        BitCount::new(match self {
            Self::General { .. } => X86_GENERAL_REGISTER_BITS,
            Self::FloatingPoint { .. } => X86_FLOAT_REGISTER_BITS,
            Self::Mmx { .. } => X86_MMX_REGISTER_BITS,
            Self::Xmm { .. } => X86_XMM_REGISTER_BITS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn architectural_banks_preserve_identity_width_and_validated_indices() {
        let index = X86RegisterIndex::new(7).unwrap();
        let banks = [
            (
                X86Register::General {
                    register: X86Register32::Eax,
                },
                32,
            ),
            (X86Register::FloatingPoint { index }, 80),
            (X86Register::Mmx { index }, 64),
            (X86Register::Xmm { index }, 128),
        ];
        for (register, width) in banks {
            assert_eq!(register.width(), BitCount::new(width));
            let json = serde_json::to_string(&register).unwrap();
            assert_eq!(
                serde_json::from_str::<X86Register>(&json).unwrap(),
                register
            );
        }
        for invalid in [
            r#"{"bank":"xmm","index":8}"#,
            r#"{"bank":"mmx","index":0,"extra":true}"#,
        ] {
            assert!(serde_json::from_str::<X86Register>(invalid).is_err());
        }
    }
}
