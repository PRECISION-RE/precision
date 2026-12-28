use object::LittleEndian;
use precision_binary_model::{ByteCount, FileOffset};
use precision_coff::{CoffRelocationField, CoffRelocationIndex, CoffRelocationRecord};
use precision_pass_host::PassBudget;

use crate::CodeViewCoffReadError;

pub(crate) struct RelocationIndex<'data>(CoffRelocationIndex<'data>);

impl<'data> RelocationIndex<'data> {
    pub(crate) fn parse(
        records: &[CoffRelocationRecord<'data>],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CodeViewCoffReadError> {
        budget.charge_storage::<Self>(0)?;
        for record in records {
            budget.checkpoint()?;
            if matches!(record.field, CoffRelocationField::NoWrite) {
                continue;
            }
            budget.charge_storage::<CoffRelocationRecord<'data>>(0)?;
        }
        Ok(Self(CoffRelocationIndex::new(records)))
    }

    pub(crate) fn field(
        &self,
        position: FileOffset,
        origin: FileOffset,
        expected: object::pe::RelocationType,
        original: &[u8],
    ) -> Result<CoffRelocationRecord<'data>, CodeViewCoffReadError> {
        let start = position
            .get()
            .checked_sub(origin.get())
            .ok_or(CodeViewCoffReadError::FieldOrigin { position, origin })?;
        let end =
            start
                .checked_add(original.len() as u64)
                .ok_or(CodeViewCoffReadError::FieldSpan {
                    position,
                    width: ByteCount::new(original.len() as u64),
                })?;
        let record = match self.0.at(start) {
            [] => return Err(CodeViewCoffReadError::MissingRelocation { position }),
            [record] => *record,
            records => {
                return Err(CodeViewCoffReadError::DuplicateRelocation {
                    position,
                    count: records.len(),
                });
            }
        };
        if let Some(other) = self
            .0
            .overlapping(start, end)
            .find(|other| other.file_offset != record.file_offset)
        {
            return Err(CodeViewCoffReadError::OverlappingRelocation {
                position,
                relocation: other.file_offset,
            });
        }
        let actual = record.raw.typ.get(LittleEndian);
        if actual != expected {
            return Err(CodeViewCoffReadError::RelocationType {
                position,
                actual,
                expected,
            });
        }
        let CoffRelocationField::Encoded { bytes, .. } = record.field else {
            return Err(CodeViewCoffReadError::FieldEncoding { position });
        };
        if bytes != original {
            return Err(CodeViewCoffReadError::FieldBytes { position });
        }
        Ok(record)
    }
}
