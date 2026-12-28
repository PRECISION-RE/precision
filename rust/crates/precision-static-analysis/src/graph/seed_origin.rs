use serde::{Deserialize, Serialize};
/// Evidence that introduces a candidate function entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SeedOrigin {
    /// Entry point declared by the image.
    EntryPoint,
    /// Address exported by the image.
    Export,
    /// Thread-local initialization callback.
    TlsCallback,
    /// Registered safe exception handler.
    SafeSeh,
    /// Explicit entry supplied by the caller.
    User,
    /// Encoded destination of a reachable near call.
    DirectCall,
    /// Method pointer in a recovered virtual-table candidate.
    VirtualTable,
    /// Cleanup or catch funclet encoded by a compiler exception descriptor.
    CxxException,
    /// Complete frame-setup pattern at a candidate entry; boundary remains a hypothesis.
    ProloguePattern,
    /// Complete near jump through a declared import slot; entry remains a hypothesis.
    ImportThunk,
    /// Executable pointer in an imported CRT initializer table; entry remains a hypothesis.
    InitializerTable,
    /// Executable handler value in a typed frame-registration hypothesis.
    SehRegistration,
    /// Filter or handler pointer in an observed compiler scope record.
    SehScope,
    /// Caller of a complete canonical SEH4 frame-registration helper.
    SehHelper,
    /// Executable address held in a data section, where a function can start and a routine stands.
    StoredAddress,
    /// Executable address an instruction copies, where a function can start and a routine stands.
    OperandAddress,
    /// Whole routine between recovered ones, which nothing recovered leads to.
    UnreachedCode,
    /// Destination of a near jump that lies outside the function of the jump, as a tail call does.
    JumpTarget,
}

impl SeedOrigin {
    /// Whether evidence of this origin can also name an inner block, so that the code decides.
    pub(crate) const fn rests_on_its_code(self) -> bool {
        match self {
            Self::StoredAddress | Self::OperandAddress | Self::UnreachedCode | Self::JumpTarget => {
                true
            }
            Self::EntryPoint
            | Self::Export
            | Self::TlsCallback
            | Self::SafeSeh
            | Self::User
            | Self::DirectCall
            | Self::VirtualTable
            | Self::CxxException
            | Self::ProloguePattern
            | Self::ImportThunk
            | Self::InitializerTable
            | Self::SehRegistration
            | Self::SehScope
            | Self::SehHelper => false,
        }
    }

    /// Whether the evidence is an instruction, so that it falls with the code that holds it.
    pub(crate) const fn is_instruction(self) -> bool {
        match self {
            Self::DirectCall | Self::OperandAddress | Self::JumpTarget => true,
            Self::EntryPoint
            | Self::Export
            | Self::TlsCallback
            | Self::SafeSeh
            | Self::User
            | Self::VirtualTable
            | Self::CxxException
            | Self::ProloguePattern
            | Self::ImportThunk
            | Self::InitializerTable
            | Self::SehRegistration
            | Self::SehScope
            | Self::SehHelper
            | Self::StoredAddress
            | Self::UnreachedCode => false,
        }
    }
}
