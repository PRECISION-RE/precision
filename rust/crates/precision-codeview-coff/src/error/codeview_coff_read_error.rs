use object::{SectionIndex, SymbolIndex};
use precision_binary_model::{AddressError, ByteCount, FileOffset};
use precision_codeview::{CodeViewReadError, CodeViewScopeReadError};
use precision_coff::CoffReadError;
use precision_pass_host::PassStop;

/// Original embedded-format interpretation, field relation or source-domain refusal.
#[derive(Debug, thiserror::Error)]
pub enum CodeViewCoffReadError {
    /// Original COFF reader refusal with its complete source chain.
    #[error("the original COFF material could not be interpreted")]
    Coff(#[source] CoffReadError),
    /// Original `CodeView` reader refusal with its complete source chain.
    #[error("the original CodeView record could not be interpreted")]
    CodeView(#[source] CodeViewReadError),
    /// Original sequential scope interpretation refusal.
    #[error("the original CodeView scope sequence could not be interpreted")]
    Scope(#[source] CodeViewScopeReadError),
    /// Original cooperative deadline or cumulative admission refusal.
    #[error("embedded CodeView/COFF interpretation stopped")]
    Stopped(#[from] PassStop),
    /// Complete stage-qualified body backing or content admission refusal.
    #[error("original function-body backing could not be admitted")]
    Body(#[source] precision_function_bodies::FunctionBodyContentError),
    /// The requested section is not an embedded symbol section.
    #[error("COFF section {section:?} is not a CodeView symbol section")]
    SectionKind {
        /// Original one-based section index.
        section: SectionIndex,
    },
    /// The declared debug section supplies no original bytes.
    #[error("CodeView section {section:?} has no original backing")]
    DebugBacking {
        /// Original one-based section index.
        section: SectionIndex,
    },
    /// The raw machine has no qualified location-field relation.
    #[error("CodeView location relations are unqualified for {machine:?}")]
    Machine {
        /// Original raw COFF machine discriminator.
        machine: object::pe::Machine,
    },
    /// An original location field precedes its owning section.
    #[error("CodeView field at {position:?} precedes section origin {origin:?}")]
    FieldOrigin {
        /// Original field position.
        position: FileOffset,
        /// Original owning-section position.
        origin: FileOffset,
    },
    /// The complete original encoded field has no representable end.
    #[error("CodeView field at {position:?} overflows width {width:?}")]
    FieldSpan {
        /// Original field position.
        position: FileOffset,
        /// Complete original encoded width.
        width: ByteCount,
    },
    /// No raw relocation starts at the complete location field.
    #[error("CodeView field at {position:?} has no relocation")]
    MissingRelocation {
        /// Original field position.
        position: FileOffset,
    },
    /// Several raw records write the same location field.
    #[error("CodeView field at {position:?} has {count} relocations")]
    DuplicateRelocation {
        /// Original field position.
        position: FileOffset,
        /// Complete number of original records at the position.
        count: usize,
    },
    /// A different complete encoded write overlaps the location field.
    #[error("CodeView field at {position:?} overlaps relocation {relocation:?}")]
    OverlappingRelocation {
        /// Original location-field position.
        position: FileOffset,
        /// Original overlapping relocation-record position.
        relocation: FileOffset,
    },
    /// The original field uses a different relocation type.
    #[error("CodeView field at {position:?} uses {actual:?}, expected {expected:?}")]
    RelocationType {
        /// Original field position.
        position: FileOffset,
        /// Original raw relocation type.
        actual: object::pe::RelocationType,
        /// Qualified required relocation type.
        expected: object::pe::RelocationType,
    },
    /// The native field interpretation does not provide complete encoded bytes.
    #[error("CodeView field at {position:?} has unqualified encoding")]
    FieldEncoding {
        /// Original location-field position.
        position: FileOffset,
    },
    /// The two readers do not refer to the same complete original field bytes.
    #[error("CodeView and COFF field bytes at {position:?} disagree")]
    FieldBytes {
        /// Original location-field position.
        position: FileOffset,
    },
    /// A short import cannot supply a primary object target.
    #[error("CodeView relocation target {symbol:?} has no object symbol")]
    ImportTarget {
        /// Original relocation target index.
        symbol: SymbolIndex,
    },
    /// The segment addend has no independently qualified original section interpretation.
    #[error("CodeView segment addend {addend} is unresolved")]
    SegmentAddend {
        /// Complete original unsigned segment addend.
        addend: u32,
    },
    /// The two location fields refer to different original section domains.
    #[error("CodeView targets {offset_symbol:?} and {segment_symbol:?} have different sections")]
    TargetSections {
        /// Original section-relative target index.
        offset_symbol: SymbolIndex,
        /// Original section-relative target domain.
        offset_section: object::pe::SymbolSection,
        /// Original segment target index.
        segment_symbol: SymbolIndex,
        /// Original segment target domain.
        segment_section: object::pe::SymbolSection,
    },
    /// The original symbol is an unresolved external declaration.
    #[error("CodeView target {symbol:?} is undefined")]
    UndefinedSymbol {
        /// Original primary-symbol index.
        symbol: SymbolIndex,
    },
    /// The original common symbol supplies storage size rather than a code section.
    #[error("CodeView target {symbol:?} is common storage of {size:?}")]
    CommonSymbol {
        /// Original primary-symbol index.
        symbol: SymbolIndex,
        /// Original common storage size.
        size: ByteCount,
    },
    /// The original absolute symbol has no executable section relation.
    #[error("CodeView target {symbol:?} is absolute")]
    AbsoluteSymbol {
        /// Original primary-symbol index.
        symbol: SymbolIndex,
    },
    /// The original debug symbol has no executable section relation.
    #[error("CodeView target {symbol:?} is a debug-domain symbol")]
    DebugSymbol {
        /// Original primary-symbol index.
        symbol: SymbolIndex,
    },
    /// The original symbol has a different nonpositive section domain.
    #[error("CodeView target {symbol:?} has invalid section {section:?}")]
    InvalidSymbolSection {
        /// Original primary-symbol index.
        symbol: SymbolIndex,
        /// Complete original signed section discriminator.
        section: object::pe::SymbolSection,
    },
    /// The original source section is not executable.
    #[error("CodeView source section {section:?} is not executable")]
    NonExecutable {
        /// Original one-based source section index.
        section: SectionIndex,
    },
    /// A section involved in the target has a nonzero header address, which the section-offset model does not admit.
    #[error("CodeView section {section:?} has the nonzero address {address:#x}")]
    NonzeroSectionAddress {
        /// Original one-based section whose header holds the address.
        section: SectionIndex,
        /// Original header virtual address.
        address: u32,
    },
    /// The declared source section has no original backing.
    #[error("CodeView source section {section:?} has no original backing")]
    CodeBacking {
        /// Original one-based source section index.
        section: SectionIndex,
    },
    /// The original procedure declares no bytes.
    #[error("CodeView procedure at {position:?} declares zero length")]
    ZeroLength {
        /// Original procedure-record position.
        position: FileOffset,
    },
    /// The recorded source span holds no bytes, so it names no section range.
    #[error("CodeView source span at {offset:?} in section {section:?} is empty")]
    EmptyCodeSpan {
        /// Original one-based section that holds the span.
        section: SectionIndex,
        /// Section-relative start of the empty span.
        offset: ByteCount,
    },
    /// The entire recorded source length is not backed.
    #[error("CodeView source span at {offset:?} in section {section:?} lacks {size:?}")]
    CodeSpanOutsideBacking {
        /// Original one-based source section.
        section: SectionIndex,
        /// Original section-relative start.
        offset: ByteCount,
        /// Complete original recorded length.
        size: ByteCount,
    },
    /// The recorded source span has no representable file-image range.
    #[error(
        "CodeView source span at {offset:?} in section {section:?} of {size:?} is not representable"
    )]
    CodeSpanNotRepresentable {
        /// Original one-based source section.
        section: SectionIndex,
        /// Original section-relative start.
        offset: ByteCount,
        /// Complete original recorded length.
        size: ByteCount,
        /// Address-space refusal of the range.
        #[source]
        source: AddressError,
    },
    /// The original code start cannot be represented as a file position.
    #[error("CodeView source start overflows origin {origin:?} by {offset:?}")]
    CodePosition {
        /// Original code-section position.
        origin: FileOffset,
        /// Original section-relative start.
        offset: ByteCount,
    },
}

impl From<CoffReadError> for CodeViewCoffReadError {
    /// A stopped COFF read is the cooperative stop, every other read failure stays a COFF refusal.
    fn from(error: CoffReadError) -> Self {
        match error {
            CoffReadError::Stopped(stop) => Self::Stopped(stop),
            other => Self::Coff(other),
        }
    }
}

impl From<CodeViewReadError> for CodeViewCoffReadError {
    /// A stopped `CodeView` read is the cooperative stop, every other read failure stays a `CodeView` refusal.
    fn from(error: CodeViewReadError) -> Self {
        match error {
            CodeViewReadError::Stopped(stop) => Self::Stopped(stop),
            other => Self::CodeView(other),
        }
    }
}

impl From<CodeViewScopeReadError> for CodeViewCoffReadError {
    /// A stopped scope read is the cooperative stop, every other read failure stays a scope refusal.
    fn from(error: CodeViewScopeReadError) -> Self {
        match error {
            CodeViewScopeReadError::Stopped(stop) => Self::Stopped(stop),
            other => Self::Scope(other),
        }
    }
}

impl From<precision_function_bodies::FunctionBodyContentError> for CodeViewCoffReadError {
    /// A stopped body admission is the cooperative stop, every other refusal stays a body refusal.
    fn from(error: precision_function_bodies::FunctionBodyContentError) -> Self {
        match error {
            precision_function_bodies::FunctionBodyContentError::Stopped(stop) => {
                Self::Stopped(stop)
            }
            other => Self::Body(other),
        }
    }
}

impl CodeViewCoffReadError {
    pub(crate) const fn is_stop(&self) -> bool {
        matches!(self, Self::Stopped(_))
    }
}

#[cfg(test)]
mod tests {
    use precision_function_bodies::FunctionBodyContentError;
    use precision_pass_host::PassStop;

    use super::{CodeViewCoffReadError, CodeViewReadError, CodeViewScopeReadError};

    #[test]
    fn a_stopped_code_view_read_is_the_cooperative_stop() {
        let error =
            CodeViewCoffReadError::from(CodeViewReadError::Stopped(PassStop::DeadlineReached));
        assert!(matches!(error, CodeViewCoffReadError::Stopped(_)));
    }

    #[test]
    fn a_stopped_scope_read_is_the_cooperative_stop() {
        let error =
            CodeViewCoffReadError::from(CodeViewScopeReadError::Stopped(PassStop::DeadlineReached));
        assert!(matches!(error, CodeViewCoffReadError::Stopped(_)));
    }

    #[test]
    fn a_stopped_body_admission_is_the_cooperative_stop() {
        let error = CodeViewCoffReadError::from(FunctionBodyContentError::Stopped(
            PassStop::DeadlineReached,
        ));
        assert!(matches!(error, CodeViewCoffReadError::Stopped(_)));
    }
}
