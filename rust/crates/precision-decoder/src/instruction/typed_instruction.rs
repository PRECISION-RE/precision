use bon::Builder;

use super::{
    ControlFlow, InstructionLength, MemoryImmediateStore, PointerWidth, SwitchInstruction,
};

/// Instruction extent, control flow and recognized operand semantics without presentation text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct TypedInstruction {
    length: InstructionLength,
    byte_fields: Option<super::InstructionByteFields>,
    control_flow: Option<ControlFlow>,
    indirect_pointer_width: Option<PointerWidth>,
    switch_instruction: Option<SwitchInstruction>,
    memory_immediate_store: Option<MemoryImmediateStore>,
    register_immediate: Option<super::RegisterImmediate>,
    decremented_register: Option<super::X86Register32>,
    branches_if_not_zero: Option<bool>,
    pushed_immediate: Option<u32>,
    pushed_register: Option<super::X86Register32>,
    pushes_every_register: Option<bool>,
    popped_register: Option<super::X86Register32>,
    absolute_register_store: Option<super::AbsoluteRegisterStore>,
    register_address: Option<super::RegisterAddress>,
    flags_written: Option<super::CpuFlags>,
    registers_read: Option<super::X86RegisterSet>,
    registers_written: Option<super::X86RegisterSet>,
    registers_written_in_full: Option<super::X86RegisterSet>,
    accumulator_read: Option<super::AccumulatorParts>,
    accumulator_written: Option<super::AccumulatorParts>,
    copied_immediate: Option<u32>,
    no_operation: Option<bool>,
    register_copy: Option<super::RegisterCopy>,
    stack_change: Option<super::StackChange>,
    return_cleanup: Option<u16>,
    stack_write: Option<super::StackWrite>,
    writes_memory: Option<bool>,
    value_load: Option<super::ValueLoad>,
    accesses_thread_block: Option<bool>,
}

impl TypedInstruction {
    /// Actual original encoded-field positions, absent when the provider does not supply them.
    pub const fn byte_fields(&self) -> Option<super::InstructionByteFields> {
        self.byte_fields
    }

    /// Absolute segment-relative register store, absent for other memory forms.
    #[must_use]
    pub const fn absolute_register_store(&self) -> Option<super::AbsoluteRegisterStore> {
        self.absolute_register_store
    }

    /// Base-and-displacement address assignment, absent for other operand forms.
    #[must_use]
    pub const fn register_address(&self) -> Option<super::RegisterAddress> {
        self.register_address
    }

    /// Immediate value pushed onto a 32-bit stack, absent for other forms.
    #[must_use]
    pub const fn pushed_immediate(&self) -> Option<u32> {
        self.pushed_immediate
    }

    /// Register saved whole on a 32-bit stack, alone or with the frame an instruction opens.
    #[must_use]
    pub const fn pushed_register(&self) -> Option<super::X86Register32> {
        self.pushed_register
    }

    /// Whether the instruction saves the eight general-purpose registers whole on a 32-bit stack.
    ///
    /// Absent when the provider does not tell.
    #[must_use]
    pub const fn pushes_every_register(&self) -> Option<bool> {
        self.pushes_every_register
    }

    /// Register loaded whole from the top of a 32-bit stack, absent for other forms.
    #[must_use]
    pub const fn popped_register(&self) -> Option<super::X86Register32> {
        self.popped_register
    }

    /// Full-width immediate assignment, absent for other instruction forms.
    #[must_use]
    pub const fn register_immediate(&self) -> Option<super::RegisterImmediate> {
        self.register_immediate
    }

    /// Full-width register decremented by one with the zero flag set from the result.
    #[must_use]
    pub const fn decremented_register(&self) -> Option<super::X86Register32> {
        self.decremented_register
    }

    /// Whether a branch depends only on the zero flag being clear.
    /// Absent when the provider does not supply the condition.
    #[must_use]
    pub const fn branches_if_not_zero(&self) -> Option<bool> {
        self.branches_if_not_zero
    }

    /// Extent of the decoded instruction in bytes.
    #[must_use]
    pub const fn length(&self) -> InstructionLength {
        self.length
    }

    /// Architectural control flow, absent when unsupported by the provider.
    #[must_use]
    pub const fn control_flow(&self) -> Option<ControlFlow> {
        self.control_flow
    }

    /// Width of a recognized near indirect memory destination.
    #[must_use]
    pub const fn indirect_pointer_width(&self) -> Option<PointerWidth> {
        self.indirect_pointer_width
    }

    /// Recognized unsigned indexed-dispatch evidence.
    #[must_use]
    pub const fn switch_instruction(&self) -> Option<SwitchInstruction> {
        self.switch_instruction
    }

    /// Condition flags the instruction writes, absent when the provider does not supply them.
    #[must_use]
    pub const fn flags_written(&self) -> Option<super::CpuFlags> {
        self.flags_written
    }

    /// General-purpose registers the instruction reads, absent when the provider does not supply them.
    ///
    /// Saving a register on the stack reads it.
    /// An instruction that gives a register a value its former value does not decide reads it not.
    #[must_use]
    pub const fn registers_read(&self) -> Option<super::X86RegisterSet> {
        self.registers_read
    }

    /// Full-width immediate moved unchanged to a register, to memory or to the stack.
    ///
    /// Operands of arithmetic, comparisons and shorter immediates are absent.
    #[must_use]
    pub const fn copied_immediate(&self) -> Option<u32> {
        self.copied_immediate
    }

    /// Whether the instruction only takes room, absent when the provider does not tell.
    #[must_use]
    pub const fn no_operation(&self) -> Option<bool> {
        self.no_operation
    }

    /// General-purpose registers the instruction writes, absent when the provider does not supply them.
    ///
    /// A call states its own writes only: the called code can write more.
    #[must_use]
    pub const fn registers_written(&self) -> Option<super::X86RegisterSet> {
        self.registers_written
    }

    /// General-purpose registers unconditionally written across all 32 bits.
    /// A partial or conditional assignment can leave part of the old value in place.
    #[must_use]
    pub const fn registers_written_in_full(&self) -> Option<super::X86RegisterSet> {
        self.registers_written_in_full
    }

    /// Bytes read from the x86 accumulator, when the decoder reports partial accesses.
    #[must_use]
    pub const fn accumulator_read(&self) -> Option<super::AccumulatorParts> {
        self.accumulator_read
    }

    /// Bytes necessarily assigned in the x86 accumulator, when partial accesses are known.
    #[must_use]
    pub const fn accumulator_written(&self) -> Option<super::AccumulatorParts> {
        self.accumulator_written
    }

    /// Full-width copy between two general-purpose registers, absent for other instruction forms.
    #[must_use]
    pub const fn register_copy(&self) -> Option<super::RegisterCopy> {
        self.register_copy
    }

    /// How the instruction moves the stack pointer, absent when it does not or in a way without a fixed form.
    ///
    /// Calls and returns state none: the called code decides.
    #[must_use]
    pub const fn stack_change(&self) -> Option<super::StackChange> {
        self.stack_change
    }

    /// Bytes of arguments released after a near return pops a full return address.
    /// A plain return releases zero. A narrower return gives no evidence about the caller's arguments.
    #[must_use]
    pub const fn return_cleanup(&self) -> Option<u16> {
        self.return_cleanup
    }

    /// Write at a fixed distance from the stack pointer or the frame register, absent for other instructions.
    #[must_use]
    pub const fn stack_write(&self) -> Option<super::StackWrite> {
        self.stack_write
    }

    /// Whether memory can be written, including implicit stores by a push, a call or a new frame.
    /// Absent when the provider does not report memory writes.
    #[must_use]
    pub const fn writes_memory(&self) -> Option<bool> {
        self.writes_memory
    }

    /// Assignment of a full register from a part of one or from memory, absent for other instructions.
    #[must_use]
    pub const fn value_load(&self) -> Option<super::ValueLoad> {
        self.value_load
    }

    /// Whether a memory operand lies in the block of the thread, which holds the chain of exception frames.
    ///
    /// Absent when the provider does not tell.
    #[must_use]
    pub const fn accesses_thread_block(&self) -> Option<bool> {
        self.accesses_thread_block
    }

    /// Full-width immediate write relative to one general-purpose base register.
    #[must_use]
    pub const fn memory_immediate_store(&self) -> Option<MemoryImmediateStore> {
        self.memory_immediate_store
    }
}
