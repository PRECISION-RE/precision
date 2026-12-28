use super::x86_mapping::X86Mapping;
use precision_abi::{StorageLocation, ValueStorage};
use precision_binary_model::X86Register;
use precision_claims::{ConventionAssertion, ValueSupport};
use precision_contract::precision::abi::v1 as wire;
use precision_contract::precision::abi::v1::{convention_assertion, storage_piece, x86register};

/// Projection of checked ABI storage and its claim support.
pub(super) struct AbiMapping;
impl AbiMapping {
    pub(super) fn support(support: &ValueSupport<ConventionAssertion>) -> wire::ConventionSupport {
        wire::ConventionSupport {
            assertion: Self::assertion(support.value()).into(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::ConventionSupport::default()
        }
    }
    pub(super) fn assertion(assertion: &ConventionAssertion) -> wire::ConventionAssertion {
        let assertion = match assertion {
            ConventionAssertion::Label { name } => {
                convention_assertion::Assertion::Label(name.as_str().to_owned())
            }
            ConventionAssertion::StackCleanup { bytes } => {
                convention_assertion::Assertion::StackCleanup(bytes.get())
            }
            ConventionAssertion::ParameterLocation { index, storage } => {
                convention_assertion::Assertion::from(wire::ParameterStorage {
                    index: index.get(),
                    storage: Self::storage(storage).into(),
                    ..wire::ParameterStorage::default()
                })
            }
            ConventionAssertion::ReturnLocation { index, storage } => {
                convention_assertion::Assertion::from(wire::ReturnStorage {
                    index: index.get(),
                    storage: Self::storage(storage).into(),
                    ..wire::ReturnStorage::default()
                })
            }
        };
        wire::ConventionAssertion {
            assertion: Some(assertion),
            ..wire::ConventionAssertion::default()
        }
    }
    pub(super) fn storage(storage: &ValueStorage) -> wire::ValueStorage {
        wire::ValueStorage {
            size: storage.size().get(),
            pieces: storage
                .pieces()
                .map(|piece| {
                    let location = match piece.location() {
                        StorageLocation::Register { slice } => {
                            storage_piece::Location::from(wire::RegisterSlice {
                                register: Self::register(slice.register()).into(),
                                offset: slice.offset().get(),
                                size: slice.size().get(),
                                ..wire::RegisterSlice::default()
                            })
                        }
                        StorageLocation::Stack { location } => {
                            storage_piece::Location::from(wire::StackLocation {
                                offset: location.offset().get(),
                                size: location.size().get(),
                                ..wire::StackLocation::default()
                            })
                        }
                    };
                    wire::StoragePiece {
                        value_offset: piece.value_offset().get(),
                        location: Some(location),
                        ..wire::StoragePiece::default()
                    }
                })
                .collect(),
            ..wire::ValueStorage::default()
        }
    }
    fn register(register: X86Register) -> wire::X86Register {
        let register = match register {
            X86Register::General { register } => {
                x86register::Register::General(X86Mapping::abi_register(register).into())
            }
            X86Register::FloatingPoint { index } => {
                x86register::Register::FloatingPoint(u32::from(index.get()))
            }
            X86Register::Mmx { index } => x86register::Register::Mmx(u32::from(index.get())),
            X86Register::Xmm { index } => x86register::Register::Xmm(u32::from(index.get())),
        };
        wire::X86Register {
            register: Some(register),
            ..wire::X86Register::default()
        }
    }
}
