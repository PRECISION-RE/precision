use object::{LittleEndian, SymbolIndex};
use precision_binary_model::FileOffset;
use precision_codeview::CodeViewProcedure;
use precision_coff::{CoffMaterial, CoffRelocationField};
use precision_pass_host::PassBudget;

use super::{CodeViewCoffLocation, RelocationIndex, code_span::code_span};
use crate::CodeViewCoffReadError;

pub(crate) fn resolve<'data>(
    material: &CoffMaterial<'data>,
    procedure: &CodeViewProcedure<'data>,
    origin: FileOffset,
    index: &RelocationIndex<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<CodeViewCoffLocation<'data>, CodeViewCoffReadError> {
    budget.checkpoint()?;
    if material.machine() != object::pe::IMAGE_FILE_MACHINE_I386 {
        return Err(CodeViewCoffReadError::Machine {
            machine: material.machine(),
        });
    }
    let fields = procedure.location_fields(budget)?;
    let offset_relocation = index.field(
        fields.offset_position,
        origin,
        object::pe::IMAGE_REL_I386_SECREL,
        fields.offset_bytes,
    )?;
    let segment_relocation = index.field(
        fields.segment_position,
        origin,
        object::pe::IMAGE_REL_I386_SECTION,
        fields.segment_bytes,
    )?;
    let offset_index = SymbolIndex(
        usize::try_from(offset_relocation.raw.symbol_table_index.get(LittleEndian))
            .unwrap_or(usize::MAX),
    );
    let segment_index = SymbolIndex(
        usize::try_from(segment_relocation.raw.symbol_table_index.get(LittleEndian))
            .unwrap_or(usize::MAX),
    );
    let offset_symbol =
        material
            .symbol(offset_index, budget)?
            .ok_or(CodeViewCoffReadError::ImportTarget {
                symbol: offset_index,
            })?;
    let segment_symbol =
        material
            .symbol(segment_index, budget)?
            .ok_or(CodeViewCoffReadError::ImportTarget {
                symbol: segment_index,
            })?;
    let CoffRelocationField::Encoded { .. } = offset_relocation.field else {
        return Err(CodeViewCoffReadError::FieldEncoding {
            position: fields.offset_position,
        });
    };
    let CoffRelocationField::Encoded {
        bits: segment_addend,
        ..
    } = segment_relocation.field
    else {
        return Err(CodeViewCoffReadError::FieldEncoding {
            position: fields.segment_position,
        });
    };
    let code = if offset_symbol.section_number != segment_symbol.section_number {
        Err(CodeViewCoffReadError::TargetSections {
            offset_symbol: offset_index,
            offset_section: offset_symbol.section_number,
            segment_symbol: segment_index,
            segment_section: segment_symbol.section_number,
        })
    } else if segment_addend != 0 {
        Err(CodeViewCoffReadError::SegmentAddend {
            addend: segment_addend,
        })
    } else {
        match code_span(
            material,
            procedure,
            &offset_relocation,
            fields.offset_position,
            budget,
        ) {
            Err(error) if error.is_stop() => return Err(error),
            located => located,
        }
    };
    budget.charge::<CodeViewCoffLocation<'data>>(0)?;
    Ok(CodeViewCoffLocation::builder()
        .offset_relocation(offset_relocation)
        .segment_relocation(segment_relocation)
        .offset_symbol(offset_symbol)
        .segment_symbol(segment_symbol)
        .code(code)
        .build())
}
