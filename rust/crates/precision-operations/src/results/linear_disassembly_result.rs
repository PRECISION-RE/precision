use precision_binary_model::VirtualAddress;
use precision_disassembly::InstructionLine;

/// One page of the linear disassembly of the code of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearDisassemblyResult {
    start: VirtualAddress,
    byte_count: u64,
    lines: Vec<InstructionLine>,
}

#[bon::bon]
impl LinearDisassemblyResult {
    /// The page `lines` of a section whose `byte_count` bytes of code start at `start`.
    #[must_use]
    #[builder]
    pub fn new(start: VirtualAddress, byte_count: u64, lines: Vec<InstructionLine>) -> Self {
        Self {
            start,
            byte_count,
            lines,
        }
    }

    /// Address of the first byte of the section's code.
    #[must_use]
    pub const fn start(&self) -> VirtualAddress {
        self.start
    }

    /// Number of bytes of code the section holds, which all pages cover.
    #[must_use]
    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }

    /// The instructions of the page, in address order.
    #[must_use]
    pub fn lines(&self) -> &[InstructionLine] {
        &self.lines
    }

    /// Transfers the instructions of the page.
    #[must_use]
    pub fn into_lines(self) -> Vec<InstructionLine> {
        self.lines
    }
}
