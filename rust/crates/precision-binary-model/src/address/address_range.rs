use precision_wire_model::WireValue;
use serde::{Deserialize, Deserializer, Serialize};

use super::address_range_fields::AddressRangeFields;
use super::address_trait::Address;
use super::error::AddressError;

/// Contiguous run of positions of one address space, from a start and a length.
///
/// The end never exceeds the 64-bit address space; the end position itself is outside the range.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AddressRange<A: Address> {
    fields: AddressRangeFields<A>,
}

impl<A: Address + std::fmt::Debug> std::fmt::Debug for AddressRange<A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AddressRange")
            .field("start", &self.fields.start)
            .field("length", &self.fields.length)
            .finish()
    }
}

impl<A: Address + Serialize> Serialize for AddressRange<A> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl<A: Address + WireValue> WireValue for AddressRange<A> {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

#[bon::bon]
impl<A: Address> AddressRange<A> {
    /// Range of `length` positions starting at `start`; a zero length is an empty range.
    ///
    /// # Errors
    ///
    /// [`AddressError::RangeEndOverflow`] when the end exceeds the 64-bit address space.
    #[builder(finish_fn = build)]
    pub fn new(start: A, length: u64) -> Result<Self, AddressError> {
        if start.to_u64().checked_add(length).is_none() {
            return Err(AddressError::RangeEndOverflow {
                start: start.to_u64(),
                length,
            });
        }
        Ok(Self {
            fields: AddressRangeFields { start, length },
        })
    }

    /// First position of the range.
    #[must_use]
    pub const fn start(&self) -> A {
        self.fields.start
    }

    /// Number of positions of the range.
    #[must_use]
    pub const fn length(&self) -> u64 {
        self.fields.length
    }

    /// First position after the range, as a 64-bit value.
    #[must_use]
    pub fn end_exclusive(&self) -> u64 {
        self.fields
            .start
            .to_u64()
            .saturating_add(self.fields.length)
    }

    /// Whether `position` lies in the range.
    #[must_use]
    pub fn contains(&self, position: A) -> bool {
        self.offset_of(position).is_some()
    }

    /// Distance of `position` from the start, `None` when it lies outside the range.
    #[must_use]
    pub fn offset_of(&self, position: A) -> Option<u64> {
        let distance = position.to_u64().checked_sub(self.fields.start.to_u64())?;
        (distance < self.fields.length).then_some(distance)
    }

    /// Position at `distance` from the start, `None` when it lies outside the range.
    #[must_use]
    pub fn position_at(&self, distance: u64) -> Option<A> {
        if distance >= self.fields.length {
            return None;
        }
        A::from_u64(self.fields.start.to_u64().checked_add(distance)?)
    }

    /// Whether the two ranges share a position.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.fields.length > 0
            && other.fields.length > 0
            && self.fields.start.to_u64() < other.end_exclusive()
            && other.fields.start.to_u64() < self.end_exclusive()
    }
}

impl<'de, A: Address + Deserialize<'de>> Deserialize<'de> for AddressRange<A> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = AddressRangeFields::<A>::deserialize(deserializer)?;
        Self::builder()
            .start(fields.start)
            .length(fields.length)
            .build()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::AddressRange;
    use crate::address::error::AddressError;
    use crate::address::{FileOffset, VirtualAddress};
    use proptest::prelude::*;

    #[test]
    fn actual_generic_range_fields_keep_decimal_spelling_and_domain_refusals() {
        use precision_wire_model::{WireNode, WireText, WireValue, project};
        use std::ops::ControlFlow;

        for (start, length) in [(0, 0), (0, u64::MAX), (u64::MAX, 0), (1, u64::MAX - 1)] {
            let file = AddressRange::builder()
                .start(FileOffset::new(start))
                .length(length)
                .build()
                .unwrap();
            let runtime = AddressRange::builder()
                .start(VirtualAddress::new(start))
                .length(length)
                .build()
                .unwrap();
            let expected =
                serde_json::json!({"start":start.to_string(),"length":length.to_string()});
            assert_eq!(serde_json::to_value(file).unwrap(), expected);
            assert_eq!(serde_json::to_value(runtime).unwrap(), expected);
            assert_eq!(
                format!("{file:?}"),
                format!(
                    "AddressRange {{ start: {:?}, length: {length} }}",
                    FileOffset::new(start)
                )
            );
            for range in [&file as &dyn WireValue, &runtime] {
                for _ in 0..2 {
                    let projected = project(range, &mut |node| {
                        let WireNode::Object(object) = node else {
                            panic!("range is an object")
                        };
                        let mut members = serde_json::Map::new();
                        assert_eq!(
                            object.visit_members(&mut |name, node| {
                                let WireText::Utf8(name) = name else {
                                    panic!("range name is declared UTF-8")
                                };
                                let WireNode::Text(WireText::Characters(characters)) = node else {
                                    panic!("range fields are decimal character strings")
                                };
                                let mut text = String::new();
                                assert_eq!(
                                    characters.visit_characters(&mut |character| {
                                        text.push(character);
                                        ControlFlow::Continue(())
                                    }),
                                    ControlFlow::Continue(())
                                );
                                assert_eq!(text.len(), characters.utf8_len());
                                assert!(members.insert(name.to_owned(), text.into()).is_none());
                                ControlFlow::Continue(())
                            }),
                            ControlFlow::Continue(())
                        );
                        assert_eq!(serde_json::Value::Object(members), expected);
                        let mut visits = 0;
                        assert_eq!(
                            object.visit_members(&mut |_, _| {
                                visits += 1;
                                ControlFlow::Break(())
                            }),
                            ControlFlow::Break(())
                        );
                        assert_eq!(visits, 1);
                        ControlFlow::Continue(())
                    });
                    assert!(matches!(
                        projected,
                        Ok(precision_wire_model::Projection::Completed)
                    ));
                }
            }
        }
        assert!(
            AddressRange::builder()
                .start(FileOffset::new(u64::MAX))
                .length(1)
                .build()
                .is_err()
        );
        assert!(
            serde_json::from_str::<AddressRange<FileOffset>>(
                r#"{"start":"18446744073709551615","length":"1"}"#
            )
            .is_err()
        );
    }

    fn range(start: u64, length: u64) -> AddressRange<FileOffset> {
        AddressRange::builder()
            .start(FileOffset::new(start))
            .length(length)
            .build()
            .unwrap()
    }

    #[test]
    fn ranges_order_by_start_then_length() {
        assert!(range(0x100, 8) < range(0x100, 16));
        assert!(range(0x100, 16) < range(0x101, 1));
    }

    #[test]
    fn a_range_ending_beyond_the_address_space_is_refused() {
        let created = AddressRange::builder()
            .start(FileOffset::new(u64::MAX))
            .length(1)
            .build();
        assert_eq!(
            created,
            Err(AddressError::RangeEndOverflow {
                start: u64::MAX,
                length: 1
            })
        );
    }

    #[test]
    fn a_range_ending_exactly_at_the_address_space_end_is_accepted() {
        assert!(
            AddressRange::builder()
                .start(FileOffset::new(u64::MAX - 4))
                .length(4)
                .build()
                .is_ok()
        );
    }

    #[test]
    fn the_start_belongs_to_the_range_and_the_end_does_not() {
        let target = range(0x400, 0x200);
        assert!(target.contains(FileOffset::new(0x400)));
        assert!(target.contains(FileOffset::new(0x5ff)));
        assert!(!target.contains(FileOffset::new(0x3ff)));
        assert!(!target.contains(FileOffset::new(0x600)));
    }

    #[test]
    fn the_offset_of_a_contained_position_is_its_distance_from_the_start() {
        assert_eq!(
            range(0x400, 0x200).offset_of(FileOffset::new(0x410)),
            Some(0x10)
        );
        assert_eq!(range(0x400, 0x200).offset_of(FileOffset::new(0x600)), None);
    }

    #[test]
    fn the_position_at_a_distance_is_none_beyond_the_length() {
        let target = range(0x400, 0x200);
        assert_eq!(target.position_at(0x1ff), Some(FileOffset::new(0x5ff)));
        assert_eq!(target.position_at(0x200), None);
    }

    #[test]
    fn adjacent_ranges_do_not_overlap_and_intersecting_ones_do() {
        assert!(!range(0, 10).overlaps(&range(10, 10)));
        assert!(range(0, 11).overlaps(&range(10, 10)));
        assert!(range(10, 10).overlaps(&range(0, 11)));
    }

    #[test]
    fn an_empty_range_overlaps_nothing() {
        assert!(!range(5, 0).overlaps(&range(0, 100)));
        assert!(!range(0, 100).overlaps(&range(5, 0)));
    }

    #[test]
    fn serialises_the_start_and_the_length_as_decimal_strings() {
        let target = AddressRange::builder()
            .start(VirtualAddress::new(4096))
            .length(512)
            .build()
            .unwrap();
        assert_eq!(
            serde_json::to_string(&target).unwrap(),
            r#"{"start":"4096","length":"512"}"#
        );
    }

    #[test]
    fn deserialising_refuses_a_range_ending_beyond_the_address_space() {
        let json = r#"{"start":"18446744073709551615","length":"1"}"#;
        assert!(serde_json::from_str::<AddressRange<VirtualAddress>>(json).is_err());
    }

    proptest! {
        #[test]
        fn every_position_at_a_distance_is_contained_and_maps_back_to_that_distance(
            start in 0..u64::MAX / 2,
            length in 1..u64::MAX / 2,
            seed in any::<u64>(),
        ) {
            let target = range(start, length);
            let distance = seed % length;
            let position = target.position_at(distance).unwrap();
            prop_assert!(target.contains(position));
            prop_assert_eq!(target.offset_of(position), Some(distance));
        }
    }
}
