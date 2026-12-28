use object::LittleEndian;
use precision_binary_model::{ByteCount, FileOffset};
use precision_codeview::CodeViewProcedure;
use precision_coff::{
    CoffMaterial, CoffRelocationRecord, CoffRelocationTarget, CoffRelocationTargetError,
    CoffSectionBacking, CoffSectionRangeError,
};
use precision_pass_host::PassBudget;

use super::CodeViewCoffCodeSpan;
use crate::CodeViewCoffReadError;

pub(super) fn code_span<'data>(
    material: &CoffMaterial<'data>,
    procedure: &CodeViewProcedure<'data>,
    relocation: &CoffRelocationRecord<'data>,
    position: FileOffset,
    budget: &mut PassBudget<'_>,
) -> Result<CodeViewCoffCodeSpan<'data>, CodeViewCoffReadError> {
    let (index, offset) = match material.relocation_target(relocation, budget) {
        Ok(CoffRelocationTarget::SectionOffset { section, offset }) => (section, offset),
        Ok(_) => return Err(CodeViewCoffReadError::FieldEncoding { position }),
        Err(error) => return Err(target_refusal(error)),
    };
    let section = material
        .section(index, budget)?
        .ok_or(CodeViewCoffReadError::CodeBacking { section: index })?;
    if !section
        .header
        .characteristics
        .get(LittleEndian)
        .contains(object::pe::IMAGE_SCN_MEM_EXECUTE)
    {
        return Err(CodeViewCoffReadError::NonExecutable { section: index });
    }
    if matches!(section.backing, CoffSectionBacking::Unbacked { .. }) {
        return Err(CodeViewCoffReadError::CodeBacking { section: index });
    }
    let length = procedure.fixed().proc_len.get();
    if length == 0 {
        return Err(CodeViewCoffReadError::ZeroLength {
            position: procedure.symbol().offset,
        });
    }
    let span = section
        .span(offset, ByteCount::new(u64::from(length)))
        .map_err(|error| span_refusal(&error))?;
    budget.charge::<CodeViewCoffCodeSpan<'data>>(0)?;
    Ok(CodeViewCoffCodeSpan::builder()
        .section(section)
        .offset(offset)
        .range(span.range)
        .bytes(span.bytes)
        .build())
}

/// The `CodeView` refusal that names the same original cause as a refused relocation target.
fn target_refusal(error: CoffRelocationTargetError) -> CodeViewCoffReadError {
    match error {
        CoffRelocationTargetError::Read(error) => CodeViewCoffReadError::from(error),
        CoffRelocationTargetError::ImportMaterial { symbol } => {
            CodeViewCoffReadError::ImportTarget { symbol }
        }
        CoffRelocationTargetError::UndefinedSymbol { symbol } => {
            CodeViewCoffReadError::UndefinedSymbol { symbol }
        }
        CoffRelocationTargetError::CommonSymbol { symbol, size } => {
            CodeViewCoffReadError::CommonSymbol { symbol, size }
        }
        CoffRelocationTargetError::AbsoluteSymbol { symbol } => {
            CodeViewCoffReadError::AbsoluteSymbol { symbol }
        }
        CoffRelocationTargetError::DebugSymbol { symbol } => {
            CodeViewCoffReadError::DebugSymbol { symbol }
        }
        CoffRelocationTargetError::InvalidSymbolSection { symbol, section } => {
            CodeViewCoffReadError::InvalidSymbolSection { symbol, section }
        }
        CoffRelocationTargetError::NonzeroSectionAddress { section, address } => {
            CodeViewCoffReadError::NonzeroSectionAddress { section, address }
        }
    }
}

/// The `CodeView` refusal that names the original section coordinates of a refused span.
fn span_refusal(error: &CoffSectionRangeError) -> CodeViewCoffReadError {
    match *error {
        CoffSectionRangeError::Unbacked { section } => {
            CodeViewCoffReadError::CodeBacking { section }
        }
        CoffSectionRangeError::OutsideBacking {
            section,
            offset,
            length,
            ..
        } => CodeViewCoffReadError::CodeSpanOutsideBacking {
            section,
            offset: ByteCount::new(u64::from(offset.get())),
            size: length,
        },
        CoffSectionRangeError::NotRepresentable {
            section,
            offset,
            length,
            source,
        } => CodeViewCoffReadError::CodeSpanNotRepresentable {
            section,
            offset: ByteCount::new(u64::from(offset.get())),
            size: length,
            source,
        },
        CoffSectionRangeError::Empty { section, offset } => CodeViewCoffReadError::EmptyCodeSpan {
            section,
            offset: ByteCount::new(u64::from(offset.get())),
        },
        CoffSectionRangeError::FilePosition { origin, offset, .. } => {
            CodeViewCoffReadError::CodePosition {
                origin,
                offset: ByteCount::new(u64::from(offset.get())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use object::{SectionIndex, SymbolIndex};
    use precision_binary_model::{AddressError, ByteCount, FileOffset};
    use precision_coff::{
        CoffReadError, CoffRelocationTargetError, CoffSectionOffset, CoffSectionRangeError,
    };
    use precision_pass_host::PassStop;

    use super::{span_refusal, target_refusal};
    use crate::CodeViewCoffReadError;

    #[test]
    fn every_non_section_target_domain_keeps_its_own_codeview_refusal() {
        let symbol = SymbolIndex(3);
        assert!(matches!(
            target_refusal(CoffRelocationTargetError::UndefinedSymbol { symbol }),
            CodeViewCoffReadError::UndefinedSymbol { symbol: found } if found == symbol
        ));
        assert!(matches!(
            target_refusal(CoffRelocationTargetError::AbsoluteSymbol { symbol }),
            CodeViewCoffReadError::AbsoluteSymbol { symbol: found } if found == symbol
        ));
        assert!(matches!(
            target_refusal(CoffRelocationTargetError::DebugSymbol { symbol }),
            CodeViewCoffReadError::DebugSymbol { symbol: found } if found == symbol
        ));
        assert!(matches!(
            target_refusal(CoffRelocationTargetError::ImportMaterial { symbol }),
            CodeViewCoffReadError::ImportTarget { symbol: found } if found == symbol
        ));
    }

    #[test]
    fn a_stopped_coff_read_stays_the_cooperative_stop() {
        let error = target_refusal(CoffRelocationTargetError::Read(CoffReadError::Stopped(
            PassStop::DeadlineReached,
        )));
        assert!(error.is_stop());
    }

    #[test]
    fn a_nonzero_section_address_is_its_own_refusal_naming_the_section() {
        let error = target_refusal(CoffRelocationTargetError::NonzeroSectionAddress {
            section: SectionIndex(2),
            address: 0x1000,
        });
        assert!(matches!(
            error,
            CodeViewCoffReadError::NonzeroSectionAddress {
                section: SectionIndex(2),
                address: 0x1000,
            }
        ));
    }

    #[test]
    fn an_outside_backing_span_keeps_its_section_offset_and_size() {
        let error = span_refusal(&CoffSectionRangeError::OutsideBacking {
            section: SectionIndex(2),
            offset: CoffSectionOffset::new(0x10),
            length: ByteCount::new(0x20),
            backed: ByteCount::new(8),
        });
        assert!(matches!(
            error,
            CodeViewCoffReadError::CodeSpanOutsideBacking {
                section: SectionIndex(2),
                offset,
                size,
            } if offset == ByteCount::new(0x10) && size == ByteCount::new(0x20)
        ));
    }

    #[test]
    fn an_unrepresentable_span_keeps_its_address_error_as_source() {
        let address_error = AddressError::RangeEndOverflow {
            start: 0x10,
            length: 0x20,
        };
        let error = span_refusal(&CoffSectionRangeError::NotRepresentable {
            section: SectionIndex(2),
            offset: CoffSectionOffset::new(0x10),
            length: ByteCount::new(0x20),
            source: address_error,
        });
        assert!(matches!(
            error,
            CodeViewCoffReadError::CodeSpanNotRepresentable {
                section: SectionIndex(2),
                offset,
                size,
                ..
            } if offset == ByteCount::new(0x10) && size == ByteCount::new(0x20)
        ));
        let source = std::error::Error::source(&error)
            .and_then(|source| source.downcast_ref::<AddressError>());
        assert_eq!(source, Some(&address_error));
    }

    #[test]
    fn an_overflowing_file_position_names_its_origin_and_offset() {
        let error = span_refusal(&CoffSectionRangeError::FilePosition {
            section: SectionIndex(2),
            origin: FileOffset::new(0x40),
            offset: CoffSectionOffset::new(0x10),
        });
        assert!(matches!(
            error,
            CodeViewCoffReadError::CodePosition {
                origin,
                offset,
            } if origin == FileOffset::new(0x40) && offset == ByteCount::new(0x10)
        ));
    }
}
