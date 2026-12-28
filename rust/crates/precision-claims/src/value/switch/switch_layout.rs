use super::switch_layout_fields::SwitchLayoutFields;
use super::{SwitchEntryEncoding, SwitchLayoutError};
use precision_binary_model::{ByteCount, StageAddress, StageRange};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Contiguous complete table entries and their address interpretation.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "SwitchLayoutFields")]
pub struct SwitchLayout {
    fields: SwitchLayoutFields,
}

impl std::fmt::Debug for SwitchLayout {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SwitchLayout")
            .field("storage", &self.fields.storage)
            .field("entry_size", &self.fields.entry_size)
            .field("encoding", &self.fields.encoding)
            .finish()
    }
}

impl Serialize for SwitchLayout {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl WireValue for SwitchLayout {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

#[bon::bon]
impl SwitchLayout {
    /// Table storage with one or more complete entries in a single image stage.
    ///
    /// # Errors
    ///
    /// Empty storage, zero entry size, partial entries or a relative base in another stage.
    #[builder(finish_fn = build)]
    pub fn new(
        storage: StageRange,
        entry_size: ByteCount,
        encoding: SwitchEntryEncoding,
    ) -> Result<Self, SwitchLayoutError> {
        if entry_size.get() == 0 {
            return Err(SwitchLayoutError::ZeroEntrySize);
        }
        if storage.length() == 0 {
            return Err(SwitchLayoutError::EmptyStorage {
                start: storage.start(),
            });
        }
        if !storage.length().is_multiple_of(entry_size.get()) {
            return Err(SwitchLayoutError::PartialEntry {
                storage,
                entry_size,
            });
        }
        if let SwitchEntryEncoding::Relative { base } = encoding
            && base.stage() != storage.stage()
        {
            return Err(SwitchLayoutError::BaseStageMismatch { base, storage });
        }
        Ok(Self {
            fields: SwitchLayoutFields {
                storage,
                entry_size,
                encoding,
            },
        })
    }
}

impl SwitchLayout {
    /// Range of bytes occupied by complete table entries.
    #[must_use]
    pub const fn storage(self) -> StageRange {
        self.fields.storage
    }
    /// Byte width of one encoded table entry.
    #[must_use]
    pub const fn entry_size(self) -> ByteCount {
        self.fields.entry_size
    }
    /// Interpretation of each stored address or signed displacement.
    #[must_use]
    pub const fn encoding(self) -> SwitchEntryEncoding {
        self.fields.encoding
    }
    /// Number of complete entries in the table.
    #[must_use]
    pub const fn entry_count(self) -> u64 {
        self.fields.storage.length() / self.fields.entry_size.get()
    }
    /// Verifies that the dispatch and table belong to one image stage.
    ///
    /// # Errors
    ///
    /// [`SwitchLayoutError::DispatchStageMismatch`] for a dispatch in another stage.
    pub fn validate_dispatch(self, dispatch: StageAddress) -> Result<(), SwitchLayoutError> {
        if dispatch.stage() == self.fields.storage.stage() {
            Ok(())
        } else {
            Err(SwitchLayoutError::DispatchStageMismatch {
                dispatch,
                storage: self.fields.storage,
            })
        }
    }
}

impl TryFrom<SwitchLayoutFields> for SwitchLayout {
    type Error = SwitchLayoutError;
    fn try_from(fields: SwitchLayoutFields) -> Result<Self, Self::Error> {
        Self::builder()
            .storage(fields.storage)
            .entry_size(fields.entry_size)
            .encoding(fields.encoding)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::{FileOffset, VirtualAddress};
    fn address(position: u64) -> StageAddress {
        StageAddress::RuntimeImage(VirtualAddress::new(position))
    }
    fn layout(
        length: u64,
        width: u64,
        encoding: SwitchEntryEncoding,
    ) -> Result<SwitchLayout, SwitchLayoutError> {
        SwitchLayout::builder()
            .storage(StageRange::new(address(0x2000), length).unwrap())
            .entry_size(ByteCount::new(width))
            .encoding(encoding)
            .build()
    }
    #[test]
    fn complete_tables_keep_entry_count_encoding_and_stage() {
        for encoding in [
            SwitchEntryEncoding::Absolute {},
            SwitchEntryEncoding::Relative {
                base: address(0x1000),
            },
        ] {
            let table = layout(12, 4, encoding).unwrap();
            assert_eq!(table.storage().length(), 12);
            assert_eq!(table.entry_size().get(), 4);
            assert_eq!(table.entry_count(), 3);
            assert_eq!(table.encoding(), encoding);
            assert!(table.validate_dispatch(address(7)).is_ok());
            let encoded = serde_json::to_string(&table).unwrap();
            assert_eq!(
                serde_json::from_str::<SwitchLayout>(&encoded).unwrap(),
                table
            );
            assert_eq!(serde_json::to_value(table).unwrap()["entry_size"], "4");
        }
        let maximum = SwitchLayout::builder()
            .storage(StageRange::new(address(0), u64::MAX).unwrap())
            .entry_size(ByteCount::new(u64::MAX))
            .encoding(SwitchEntryEncoding::Absolute {})
            .build()
            .unwrap();
        assert_eq!(maximum.entry_count(), 1);
    }
    #[test]
    fn incomplete_storage_zero_sizes_and_mixed_stages_have_distinct_refusals() {
        assert_eq!(
            layout(0, 4, SwitchEntryEncoding::Absolute {}).unwrap_err(),
            SwitchLayoutError::EmptyStorage {
                start: address(0x2000)
            }
        );
        assert_eq!(
            layout(12, 0, SwitchEntryEncoding::Absolute {}).unwrap_err(),
            SwitchLayoutError::ZeroEntrySize
        );
        assert!(matches!(
            layout(11, 4, SwitchEntryEncoding::Absolute {}),
            Err(SwitchLayoutError::PartialEntry { .. })
        ));
        let base = StageAddress::FileImage(FileOffset::new(0x2000));
        assert!(matches!(
            layout(12, 4, SwitchEntryEncoding::Relative { base }),
            Err(SwitchLayoutError::BaseStageMismatch { .. })
        ));
        assert!(matches!(
            layout(12, 4, SwitchEntryEncoding::Absolute {})
                .unwrap()
                .validate_dispatch(base),
            Err(SwitchLayoutError::DispatchStageMismatch { .. })
        ));
    }
    #[test]
    fn deserialization_revalidates_every_layout_invariant() {
        let valid = layout(12, 4, SwitchEntryEncoding::Absolute {}).unwrap();
        let mut encoded = serde_json::to_value(valid).unwrap();
        encoded["entry_size"] = "0".into();
        assert!(serde_json::from_value::<SwitchLayout>(encoded).is_err());
        let mut encoded = serde_json::to_value(valid).unwrap();
        encoded["storage"]["range"]["length"] = "11".into();
        assert!(serde_json::from_value::<SwitchLayout>(encoded).is_err());
        let mut encoded = serde_json::to_value(valid).unwrap();
        encoded["encoding"] = serde_json::to_value(SwitchEntryEncoding::Relative {
            base: StageAddress::FileImage(FileOffset::new(0)),
        })
        .unwrap();
        assert!(serde_json::from_value::<SwitchLayout>(encoded).is_err());
    }
}
