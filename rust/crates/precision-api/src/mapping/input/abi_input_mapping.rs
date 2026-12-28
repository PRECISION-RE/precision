use crate::mapping::input_validation::InputValidation;
use crate::mapping::x86_mapping::X86Mapping;
use connectrpc::ConnectError;
use precision_abi::{
    CallingConventionName, ParameterIndex, RegisterSlice, ReturnIndex, StackLocation,
    StorageLocation, StoragePiece, ValueStorage,
};
use precision_binary_model::{
    BitCount, ByteCount, ByteDisplacement, X86Register, X86RegisterIndex,
};
use precision_claims::ConventionAssertion;
use precision_contract::precision::abi::v1 as wire;

/// Checked input conversion of independent ABI assertions and storage.
pub(super) struct AbiInputMapping;
impl AbiInputMapping {
    pub(super) fn entry_count(assertion: &wire::ConventionAssertion) -> usize {
        use wire::convention_assertion::Assertion;
        match assertion.assertion.as_ref() {
            Some(Assertion::Parameter(parameter)) => parameter.storage.pieces.len(),
            Some(Assertion::Return(output)) => output.storage.pieces.len(),
            Some(Assertion::Label(_) | Assertion::StackCleanup(_)) | None => 0,
        }
    }
    pub(super) fn assertion(
        assertion: &wire::ConventionAssertion,
    ) -> Result<ConventionAssertion, ConnectError> {
        use wire::convention_assertion::Assertion;
        Ok(
            match assertion
                .assertion
                .as_ref()
                .ok_or_else(|| InputValidation::missing("convention.assertion"))?
            {
                Assertion::Label(name) => ConventionAssertion::Label {
                    name: CallingConventionName::new(name).map_err(InputValidation::of)?,
                },
                Assertion::StackCleanup(bytes) => ConventionAssertion::StackCleanup {
                    bytes: ByteCount::new(*bytes),
                },
                Assertion::Parameter(parameter) => ConventionAssertion::ParameterLocation {
                    index: ParameterIndex::new(parameter.index),
                    storage: Self::storage(&parameter.storage)?,
                },
                Assertion::Return(output) => ConventionAssertion::ReturnLocation {
                    index: ReturnIndex::new(output.index),
                    storage: Self::storage(&output.storage)?,
                },
            },
        )
    }
    fn storage(storage: &wire::ValueStorage) -> Result<ValueStorage, ConnectError> {
        ValueStorage::builder()
            .size(BitCount::new(storage.size))
            .pieces(
                storage
                    .pieces
                    .iter()
                    .map(Self::piece)
                    .collect::<Result<_, _>>()?,
            )
            .build()
            .map_err(InputValidation::of)
    }
    fn piece(piece: &wire::StoragePiece) -> Result<StoragePiece, ConnectError> {
        use wire::storage_piece::Location;
        let location = match piece
            .location
            .as_ref()
            .ok_or_else(|| InputValidation::missing("piece.location"))?
        {
            Location::Register(slice) => StorageLocation::Register {
                slice: RegisterSlice::builder()
                    .register(Self::register(&slice.register)?)
                    .offset(BitCount::new(slice.offset))
                    .size(BitCount::new(slice.size))
                    .build()
                    .map_err(InputValidation::of)?,
            },
            Location::Stack(stack) => StorageLocation::Stack {
                location: StackLocation::builder()
                    .offset(ByteDisplacement::new(stack.offset))
                    .size(BitCount::new(stack.size))
                    .build()
                    .map_err(InputValidation::of)?,
            },
        };
        Ok(StoragePiece::builder()
            .value_offset(BitCount::new(piece.value_offset))
            .location(location)
            .build())
    }
    fn register(register: &wire::X86Register) -> Result<X86Register, ConnectError> {
        use wire::x86register::Register;
        let index = |index: u32| {
            X86RegisterIndex::new(u8::try_from(index).map_err(InputValidation::of)?)
                .map_err(InputValidation::of)
        };
        Ok(
            match register
                .register
                .as_ref()
                .ok_or_else(|| InputValidation::missing("register"))?
            {
                Register::General(register) => X86Register::General {
                    register: X86Mapping::parse_abi_register(*register)?,
                },
                Register::FloatingPoint(value) => X86Register::FloatingPoint {
                    index: index(*value)?,
                },
                Register::Mmx(value) => X86Register::Mmx {
                    index: index(*value)?,
                },
                Register::Xmm(value) => X86Register::Xmm {
                    index: index(*value)?,
                },
            },
        )
    }
}
