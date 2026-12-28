use std::ops::Bound::{Excluded, Included};

use precision_coff::CoffSectionOffset;

use super::constants::TABLE_ENTRY_BYTES;
use super::{
    CoffTableEndKind, CoffTableLayout, CoffTableSegment, CoffTableStartKind, CoffTableUnresolved,
};

impl CoffTableLayout<'_> {
    /// The dispatch table segment that a dispatch addressing `destination` reads.
    ///
    /// The anchor is `destination` when it is an absolute address field.
    /// Otherwise the anchor is the target symbol value, when that is one.
    /// The run is the maximal four-byte-step field sequence containing the anchor.
    ///
    /// # Errors
    /// No absolute address field at either candidate, or a label boundary that is not a whole number of entries.
    pub fn segment(
        &self,
        destination: CoffSectionOffset,
        target_symbol: Option<CoffSectionOffset>,
    ) -> Result<CoffTableSegment, CoffTableUnresolved> {
        let (anchor, start_kind) = self.anchor(destination, target_symbol)?;
        let (run_start, run_end) = self.run_around(anchor);
        let start = self
            .labels
            .range((Included(run_start), Included(anchor)))
            .next_back()
            .copied()
            .unwrap_or(run_start);
        let (end, end_kind) = self.end_after(anchor, run_end);
        let whole_entries = start.saturating_sub(run_start) % TABLE_ENTRY_BYTES == 0
            && end.saturating_sub(start) % TABLE_ENTRY_BYTES == 0;
        if !whole_entries {
            return Err(CoffTableUnresolved::MisalignedBoundary);
        }
        Ok(CoffTableSegment::builder()
            .section(self.section)
            .anchor(CoffSectionOffset::new(anchor))
            .start(CoffSectionOffset::new(start))
            .end(CoffSectionOffset::new(end))
            .start_kind(start_kind)
            .end_kind(end_kind)
            .executable(self.executable)
            .build())
    }

    /// The anchor offset and the evaluation that produced it.
    fn anchor(
        &self,
        destination: CoffSectionOffset,
        target_symbol: Option<CoffSectionOffset>,
    ) -> Result<(u32, CoffTableStartKind), CoffTableUnresolved> {
        if self.absolute_fields.contains_key(&destination.get()) {
            return Ok((destination.get(), CoffTableStartKind::DestinationField));
        }
        match target_symbol {
            Some(symbol) if self.absolute_fields.contains_key(&symbol.get()) => {
                Ok((symbol.get(), CoffTableStartKind::TargetSymbolField))
            }
            _ => Err(CoffTableUnresolved::NoFieldAtDestination),
        }
    }

    /// First field start and first offset past the last field of the run containing `anchor`.
    fn run_around(&self, anchor: u32) -> (u32, u32) {
        let mut run_start = anchor;
        while let Some(previous) = run_start
            .checked_sub(TABLE_ENTRY_BYTES)
            .filter(|previous| self.absolute_fields.contains_key(previous))
        {
            run_start = previous;
        }
        let mut run_end = anchor.saturating_add(TABLE_ENTRY_BYTES);
        while self.absolute_fields.contains_key(&run_end) {
            run_end = run_end.saturating_add(TABLE_ENTRY_BYTES);
        }
        (run_start, run_end)
    }

    /// The first label after `anchor` inside the run, else the run end with the reason it stops.
    fn end_after(&self, anchor: u32, run_end: u32) -> (u32, CoffTableEndKind) {
        if let Some(label) = self
            .labels
            .range((Excluded(anchor), Excluded(run_end)))
            .next()
        {
            return (*label, CoffTableEndKind::Label);
        }
        if u64::from(run_end) >= self.size {
            (run_end, CoffTableEndKind::SectionEnd)
        } else if self.foreign_fields.contains(&run_end) {
            (run_end, CoffTableEndKind::ForeignField)
        } else {
            (run_end, CoffTableEndKind::RunEnd)
        }
    }
}

#[cfg(test)]
mod tests {
    use object::SectionIndex;
    use precision_coff::{CoffMaterial, CoffSectionOffset};
    use precision_fixtures::{
        FixtureRelocation, FixtureSection, FixtureSymbol, TEXT_CHARACTERISTICS, object,
    };
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    use super::super::constants::TABLE_ENTRY_BYTES;
    use super::super::{
        CoffTableEndKind, CoffTableLayout, CoffTableStartKind, CoffTableUnresolved,
    };

    /// Section size of the fixtures, large enough that no run reaches the section end.
    const LARGE_SECTION_BYTES: u64 = 64;
    /// Section-relative offset of the first field of the memcpy-form run.
    const MEMCPY_RUN_START: u32 = 676;
    /// Section-relative offset of the last field of the memcpy-form run, the negative-index anchor.
    const MEMCPY_RUN_LAST: u32 = 704;
    /// Number of fields in the memcpy-form run.
    const MEMCPY_RUN_FIELDS: u32 = 8;
    /// Section number of the one executable section of the fixtures.
    const TEXT_SECTION: i16 = 1;

    /// The object of one executable section with DIR32 fields, foreign four-byte fields and labels.
    fn layout_object(size: u64, fields: &[u32], foreign: &[u32], labels: &[u32]) -> Vec<u8> {
        let dir32 = fields.iter().map(|&offset| FixtureRelocation {
            offset,
            typ: object::pe::IMAGE_REL_I386_DIR32.0,
            symbol: 0,
        });
        let other = foreign.iter().map(|&offset| FixtureRelocation {
            offset,
            typ: object::pe::IMAGE_REL_I386_REL32.0,
            symbol: 0,
        });
        let section = FixtureSection {
            name: (*b".text\0\0\0").into(),
            characteristics: TEXT_CHARACTERISTICS,
            bytes: vec![0; usize::try_from(size).unwrap_or_default()],
            relocations: dir32.chain(other).collect(),
        };
        // Symbol 0 is the section definition that the relocations name; it is no label.
        let symbols: Vec<FixtureSymbol> = std::iter::once(FixtureSymbol::SectionDefinition {
            section: TEXT_SECTION,
            association: None,
        })
        .chain(labels.iter().map(|&value| FixtureSymbol::Label {
            section: TEXT_SECTION,
            value,
        }))
        .collect();
        object(&[section], &symbols)
    }

    /// Runs `check` on the layout that the reader takes from the object of `layout_object`.
    fn with_layout<R>(
        size: u64,
        fields: &[u32],
        foreign: &[u32],
        labels: &[u32],
        check: impl FnOnce(&CoffTableLayout<'_>) -> R,
    ) -> R {
        let bytes = layout_object(size, fields, foreign, labels);
        let bounds = ResourceBounds::default();
        let ctx = precision_fixtures::checked_pass_context(
            &bounds,
            CoffMaterial::resource_declarations(),
        );
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();
        let layout = CoffTableLayout::read(&material, SectionIndex(1), &mut budget).unwrap();
        check(&layout)
    }

    fn offset(value: u32) -> CoffSectionOffset {
        CoffSectionOffset::new(value)
    }

    #[test]
    fn destination_field_run_ends_at_the_run_end() {
        with_layout(LARGE_SECTION_BYTES, &[8, 12, 16, 20], &[], &[], |layout| {
            let segment = layout
                .segment(offset(16), None)
                .expect("field at destination");
            assert_eq!(segment.start, offset(8));
            assert_eq!(segment.end, offset(24));
            assert_eq!(segment.entry_count(), 4);
            assert_eq!(segment.start_kind, CoffTableStartKind::DestinationField);
            assert_eq!(segment.end_kind, CoffTableEndKind::RunEnd);
        });
    }

    #[test]
    fn negative_index_anchor_on_the_last_field_keeps_the_whole_run() {
        let fields: Vec<u32> = (0..MEMCPY_RUN_FIELDS)
            .map(|step| MEMCPY_RUN_START + step * TABLE_ENTRY_BYTES)
            .collect();
        with_layout(
            u64::from(MEMCPY_RUN_LAST + TABLE_ENTRY_BYTES),
            &fields,
            &[],
            &[],
            |layout| {
                let segment = layout
                    .segment(offset(MEMCPY_RUN_LAST), None)
                    .expect("last field of the run");
                assert_eq!(segment.start, offset(MEMCPY_RUN_START));
                assert_eq!(segment.end, offset(MEMCPY_RUN_LAST + TABLE_ENTRY_BYTES));
                assert_eq!(segment.entry_count(), MEMCPY_RUN_FIELDS);
                assert_eq!(segment.anchor, offset(MEMCPY_RUN_LAST));
            },
        );
    }

    #[test]
    fn target_symbol_supplies_the_anchor_when_the_destination_is_no_field() {
        with_layout(LARGE_SECTION_BYTES, &[16, 20], &[], &[], |layout| {
            let segment = layout
                .segment(offset(2), Some(offset(16)))
                .expect("symbol names a field");
            assert_eq!(segment.anchor, offset(16));
            assert_eq!(segment.start_kind, CoffTableStartKind::TargetSymbolField);
        });
    }

    #[test]
    fn no_field_at_either_candidate_is_unresolved() {
        with_layout(LARGE_SECTION_BYTES, &[16], &[], &[], |layout| {
            assert_eq!(
                layout.segment(offset(2), Some(offset(6))),
                Err(CoffTableUnresolved::NoFieldAtDestination)
            );
            assert_eq!(
                layout.segment(offset(2), None),
                Err(CoffTableUnresolved::NoFieldAtDestination)
            );
        });
    }

    #[test]
    fn label_after_the_anchor_inside_the_run_ends_the_table() {
        with_layout(
            LARGE_SECTION_BYTES,
            &[0, 4, 8, 12, 16, 20, 24, 28],
            &[],
            &[8],
            |layout| {
                let segment = layout.segment(offset(4), None).expect("field");
                assert_eq!(segment.start, offset(0));
                assert_eq!(segment.end, offset(8));
                assert_eq!(segment.entry_count(), 2);
                assert_eq!(segment.end_kind, CoffTableEndKind::Label);
            },
        );
    }

    #[test]
    fn label_at_or_before_the_anchor_starts_the_table() {
        with_layout(
            LARGE_SECTION_BYTES,
            &[0, 4, 8, 12, 16, 20, 24, 28],
            &[],
            &[8],
            |layout| {
                let segment = layout.segment(offset(12), None).expect("field");
                assert_eq!(segment.start, offset(8));
                assert_eq!(segment.end, offset(32));
                assert_eq!(segment.entry_count(), 6);
                assert_eq!(segment.end_kind, CoffTableEndKind::RunEnd);
            },
        );
    }

    #[test]
    fn label_outside_the_run_does_not_bound_it() {
        with_layout(LARGE_SECTION_BYTES, &[8, 12], &[], &[40], |layout| {
            let segment = layout.segment(offset(8), None).expect("field");
            assert_eq!(segment.end, offset(16));
            assert_eq!(segment.end_kind, CoffTableEndKind::RunEnd);
        });
    }

    #[test]
    fn run_reaching_the_section_end_is_bounded_by_it() {
        with_layout(LARGE_SECTION_BYTES, &[56, 60], &[], &[], |layout| {
            let segment = layout.segment(offset(56), None).expect("field");
            assert_eq!(segment.end, offset(64));
            assert_eq!(segment.end_kind, CoffTableEndKind::SectionEnd);
        });
    }

    #[test]
    fn foreign_four_byte_field_adjoining_the_run_is_its_end() {
        with_layout(LARGE_SECTION_BYTES, &[8, 12], &[16], &[], |layout| {
            let segment = layout.segment(offset(8), None).expect("field");
            assert_eq!(segment.end, offset(16));
            assert_eq!(segment.end_kind, CoffTableEndKind::ForeignField);
        });
    }

    #[test]
    fn label_splitting_an_entry_is_a_misaligned_boundary() {
        with_layout(LARGE_SECTION_BYTES, &[0, 4, 8], &[], &[6], |layout| {
            assert_eq!(
                layout.segment(offset(0), None),
                Err(CoffTableUnresolved::MisalignedBoundary)
            );
        });
    }
}
