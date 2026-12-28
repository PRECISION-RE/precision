//! Decoders and values the tests share.

use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_decoder::{
    DecodeError, DecodedInstruction, Decoder, InstructionLength, Mnemonic, Operand, OperandKind,
};
use precision_disassembly::{DisassemblyDocument, SweepEntry};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

pub(crate) fn document(entries: &[SweepEntry]) -> DisassemblyDocument {
    let context = context(ResourceBounds::default());
    DisassemblyDocument::from_entries(entries, &mut PassBudget::new(&context)).unwrap()
}

pub(crate) fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

/// Address of the first byte the tests sweep.
pub(crate) const BASE: u64 = 0x0040_1000;

pub(crate) fn base() -> VirtualAddress {
    VirtualAddress::new(BASE)
}

/// What a scripted decoder does at a byte.
#[derive(Debug, Clone)]
enum Behaviour {
    Instruction { length: u8, mnemonic: &'static str },
    Failure(DecodeError),
    Panic,
}

/// A decoder that reads the instruction its script gives for the first byte, and finds no instruction at a byte
/// the script does not list.
#[derive(Debug, Clone)]
pub(crate) struct ScriptedDecoder {
    name: &'static str,
    script: BTreeMap<u8, Behaviour>,
}

impl ScriptedDecoder {
    pub(crate) fn named(name: &'static str) -> Self {
        Self {
            name,
            script: BTreeMap::new(),
        }
    }

    /// At `byte`, an instruction of `length` bytes spelled `mnemonic`.
    pub(crate) fn instruction(mut self, byte: u8, length: u8, mnemonic: &'static str) -> Self {
        self.script
            .insert(byte, Behaviour::Instruction { length, mnemonic });
        self
    }

    /// At `byte`, the failure `error`.
    pub(crate) fn failing(mut self, byte: u8, error: DecodeError) -> Self {
        self.script.insert(byte, Behaviour::Failure(error));
        self
    }

    /// At `byte`, a panic.
    pub(crate) fn panicking(mut self, byte: u8) -> Self {
        self.script.insert(byte, Behaviour::Panic);
        self
    }
}

impl Decoder for ScriptedDecoder {
    fn name(&self) -> &str {
        self.name
    }

    fn decode(
        &self,
        bytes: &[u8],
        _address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        let first = bytes.first().ok_or(DecodeError::NoBytes)?;
        match self.script.get(first) {
            None => Err(DecodeError::Invalid),
            Some(Behaviour::Failure(error)) => Err(*error),
            Some(Behaviour::Panic) => panic!("the scripted decoder panics at {first:#04x}"),
            Some(Behaviour::Instruction { length, mnemonic }) => Ok(DecodedInstruction::builder()
                .typed(
                    precision_decoder::TypedInstruction::builder()
                        .length(InstructionLength::new(*length).ok_or(DecodeError::Invalid)?)
                        .build(),
                )
                .mnemonic(Mnemonic::new(mnemonic).map_err(|_| DecodeError::Invalid)?)
                .operands(Vec::new())
                .build()),
        }
    }
}

/// An instruction built from its parts.
pub(crate) fn instruction(
    length: u8,
    mnemonic: &str,
    operands: &[(OperandKind, &str)],
) -> DecodedInstruction {
    DecodedInstruction::builder()
        .typed(
            precision_decoder::TypedInstruction::builder()
                .length(InstructionLength::new(length).unwrap())
                .build(),
        )
        .mnemonic(Mnemonic::new(mnemonic).unwrap())
        .operands(
            operands
                .iter()
                .map(|(kind, text)| Operand::new(*kind, (*text).to_owned()))
                .collect(),
        )
        .build()
}
