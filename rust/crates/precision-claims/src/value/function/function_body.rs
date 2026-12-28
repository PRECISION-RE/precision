use super::error::FunctionBodyError;
use super::function_body_fields::FunctionBodyFields;
use super::validate_body_range::validate_body_range;
use nonempty::NonEmpty;
use precision_binary_model::{ImageStage, StageAddress, StageRange};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Canonical byte coverage of one function, retaining gaps and a single image stage.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "FunctionBodyFields<Vec<StageRange>>")]
pub struct FunctionBody {
    pub(super) fields: FunctionBodyFields<NonEmpty<StageRange>>,
}

impl std::fmt::Debug for FunctionBody {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FunctionBody")
            .field("ranges", &self.fields.ranges)
            .finish()
    }
}

impl Serialize for FunctionBody {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl WireValue for FunctionBody {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

impl FunctionBody {
    /// Normalize nonempty ranges into sorted maximal runs; overlaps and adjacency coalesce.
    ///
    /// # Errors
    ///
    /// [`FunctionBodyError::Empty`], [`FunctionBodyError::EmptyRange`] or [`FunctionBodyError::MixedStages`].
    pub fn new(mut ranges: Vec<StageRange>) -> Result<Self, FunctionBodyError> {
        let stage = ranges.first().ok_or(FunctionBodyError::Empty)?.stage();
        for range in &ranges {
            validate_body_range(*range, stage)?;
        }
        ranges.sort_unstable();
        let mut merged: Vec<StageRange> = Vec::with_capacity(ranges.len());
        for range in ranges {
            if let Some(previous) = merged.last_mut()
                && previous.end_exclusive() >= range.start().get()
            {
                let end = previous.end_exclusive().max(range.end_exclusive());
                *previous = StageRange::new(previous.start(), end - previous.start().get())?;
            } else {
                merged.push(range);
            }
        }
        Ok(Self {
            fields: FunctionBodyFields {
                ranges: NonEmpty::from_vec(merged).ok_or(FunctionBodyError::Empty)?,
            },
        })
    }

    /// Disjoint non-adjacent byte ranges, sorted by address.
    pub fn ranges(&self) -> impl ExactSizeIterator<Item = &StageRange> + '_ {
        self.fields.ranges.iter()
    }

    /// Compares canonical ranges while checking every fixed-size element.
    ///
    /// # Errors
    /// Original caller checkpoint refusal.
    pub(crate) fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut (impl FnMut() -> Result<(), E> + ?Sized),
    ) -> Result<std::cmp::Ordering, E> {
        checkpoint()?;
        let mut left = self.ranges();
        let mut right = other.ranges();
        loop {
            checkpoint()?;
            match (left.next(), right.next()) {
                (Some(left), Some(right)) => {
                    let ordering = left.cmp(right);
                    if !ordering.is_eq() {
                        return Ok(ordering);
                    }
                }
                (None, Some(_)) => return Ok(std::cmp::Ordering::Less),
                (Some(_), None) => return Ok(std::cmp::Ordering::Greater),
                (None, None) => return Ok(std::cmp::Ordering::Equal),
            }
        }
    }

    /// Image stage of every body range.
    #[must_use]
    pub const fn stage(&self) -> ImageStage {
        self.fields.ranges.first().stage()
    }

    /// Whether the asserted function body contains its entry address.
    ///
    /// # Errors
    ///
    /// [`FunctionBodyError::EntryOutside`] when the entry is outside every range or in another stage.
    pub fn validate_entry(&self, entry: StageAddress) -> Result<(), FunctionBodyError> {
        super::validate_entry_coverage(
            entry,
            self.fields.ranges.iter().any(|range| range.contains(entry)),
        )
    }
}

impl TryFrom<FunctionBodyFields<Vec<StageRange>>> for FunctionBody {
    type Error = FunctionBodyError;
    fn try_from(fields: FunctionBodyFields<Vec<StageRange>>) -> Result<Self, Self::Error> {
        Self::new(fields.ranges)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::{FileOffset, VirtualAddress};

    fn runtime(start: u64, length: u64) -> StageRange {
        StageRange::new(
            StageAddress::RuntimeImage(VirtualAddress::new(start)),
            length,
        )
        .unwrap()
    }

    #[test]
    fn equivalent_partitions_share_one_canonical_body_and_gaps_stay_uncovered() {
        let expected = FunctionBody::new(vec![runtime(0x1000, 32), runtime(0x1040, 8)]).unwrap();
        let partitioned = FunctionBody::new(vec![
            runtime(0x1040, 8),
            runtime(0x1010, 16),
            runtime(0x1008, 12),
            runtime(0x1000, 16),
            runtime(0x1000, 16),
        ])
        .unwrap();
        assert_eq!(partitioned, expected);
        assert_eq!(partitioned.ranges().len(), 2);
        assert_eq!(partitioned.stage(), ImageStage::RuntimeImage);
        assert!(
            partitioned
                .validate_entry(StageAddress::RuntimeImage(VirtualAddress::new(0x101f)))
                .is_ok()
        );
        assert!(matches!(
            partitioned.validate_entry(StageAddress::RuntimeImage(VirtualAddress::new(0x1020))),
            Err(FunctionBodyError::EntryOutside { .. })
        ));
        assert_eq!(
            serde_json::to_vec(&partitioned).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
    }

    #[test]
    fn checked_comparison_preserves_canonical_range_order_and_first_stop() {
        let bodies = [
            FunctionBody::new(vec![runtime(0x1000, 16)]).unwrap(),
            FunctionBody::new(vec![runtime(0x1000, 16), runtime(0x2000, 8)]).unwrap(),
            FunctionBody::new(vec![runtime(0x1000, 32)]).unwrap(),
        ];
        for left in &bodies {
            for right in &bodies {
                assert_eq!(
                    left.compare_checked(right, &mut || Ok::<_, ()>(()))
                        .unwrap(),
                    left.cmp(right),
                );
            }
        }
        let mut checks = 0;
        let stopped = bodies[1].compare_checked(&bodies[1], &mut || {
            checks += 1;
            if checks == 3 { Err("stop") } else { Ok(()) }
        });
        assert!(matches!(stopped, Err("stop")));
        assert_eq!(checks, 3);
    }

    #[test]
    fn empty_and_mixed_stage_bodies_have_distinct_typed_refusals() {
        assert_eq!(FunctionBody::new(Vec::new()), Err(FunctionBodyError::Empty));
        assert!(matches!(
            FunctionBody::new(vec![runtime(0x1000, 0)]),
            Err(FunctionBodyError::EmptyRange { .. })
        ));
        let file = StageRange::new(StageAddress::FileImage(FileOffset::new(0x1000)), 16).unwrap();
        assert!(matches!(
            FunctionBody::new(vec![runtime(0x1000, 16), file]),
            Err(FunctionBodyError::MixedStages { .. })
        ));
        let body = FunctionBody::new(vec![file]).unwrap();
        assert_eq!(body.stage(), ImageStage::FileImage);
        assert!(body.validate_entry(file.start()).is_ok());
        assert!(matches!(
            body.validate_entry(StageAddress::RuntimeImage(VirtualAddress::new(0x1000))),
            Err(FunctionBodyError::EntryOutside { .. })
        ));
    }

    #[test]
    fn deserialization_validates_and_normalizes_body_ranges() {
        let body = FunctionBody::new(vec![runtime(0x1000, 16)]).unwrap();
        assert_eq!(
            serde_json::from_slice::<FunctionBody>(&serde_json::to_vec(&body).unwrap()).unwrap(),
            body
        );
        assert!(serde_json::from_str::<FunctionBody>(r#"{"ranges":[]}"#).is_err());
        assert!(serde_json::from_str::<FunctionBody>(r#"{"ranges":[],"extra":1}"#).is_err());
    }
    proptest::proptest! {
        #[test]
        fn normalization_preserves_exact_byte_coverage(
            spans in proptest::collection::vec((0_u64..64, 1_u64..16), 1..32),
        ) {
            let original: Vec<_> = spans.into_iter().map(|(start, length)| runtime(start, length)).collect();
            let body = FunctionBody::new(original.clone()).unwrap();
            for position in 0..80 {
                let address = StageAddress::RuntimeImage(VirtualAddress::new(position));
                proptest::prop_assert_eq!(body.ranges().any(|range| range.contains(address)),
                    original.iter().any(|range| range.contains(address)));
            }
            for (left, right) in body.ranges().zip(body.ranges().skip(1)) {
                proptest::prop_assert!(left.end_exclusive() < right.start().get());
            }
        }
    }
}
