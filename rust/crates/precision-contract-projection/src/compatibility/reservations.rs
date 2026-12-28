use std::collections::{BTreeMap, BTreeSet};

use buffa_descriptor::DescriptorPool;
use buffa_descriptor::generated::descriptor::{DescriptorProto, EnumDescriptorProto};

/// The numbers and names a message or an enum reserves, as numbers in half-open ranges.
#[derive(Debug, Clone, Default)]
pub(super) struct Reservations {
    ranges: Vec<(i64, i64)>,
    names: BTreeSet<String>,
}

impl Reservations {
    /// The reservations of a message; its ranges end before their last number.
    pub(super) fn of_message(message: &DescriptorProto) -> Self {
        Self {
            ranges: message
                .reserved_range
                .iter()
                .map(|range| {
                    (
                        i64::from(range.start.unwrap_or_default()),
                        i64::from(range.end.unwrap_or_default()),
                    )
                })
                .collect(),
            names: message.reserved_name.iter().cloned().collect(),
        }
    }

    /// The reservations of an enum; its ranges end with their last number.
    pub(super) fn of_enum(enumeration: &EnumDescriptorProto) -> Self {
        Self {
            ranges: enumeration
                .reserved_range
                .iter()
                .map(|range| {
                    (
                        i64::from(range.start.unwrap_or_default()),
                        i64::from(range.end.unwrap_or_default()).saturating_add(1),
                    )
                })
                .collect(),
            names: enumeration.reserved_name.iter().cloned().collect(),
        }
    }

    pub(super) fn contains_number(&self, number: i64) -> bool {
        self.ranges
            .iter()
            .any(|(start, end)| *start <= number && number < *end)
    }

    pub(super) fn contains_name(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Whether every number of `start..end` is reserved, the ranges taken together.
    pub(super) fn covers(&self, start: i64, end: i64) -> bool {
        let mut merged = self.ranges.clone();
        merged.sort_unstable();
        let mut reached = start;
        for (range_start, range_end) in merged {
            if range_start > reached {
                break;
            }
            reached = reached.max(range_end);
        }
        reached >= end
    }

    pub(super) fn ranges(&self) -> &[(i64, i64)] {
        &self.ranges
    }

    pub(super) const fn names(&self) -> &BTreeSet<String> {
        &self.names
    }
}

/// The raw descriptors of the messages and enums of a pool, by full name, where the reservations are kept.
#[derive(Debug, Default)]
pub(super) struct RawIndex<'a> {
    messages: BTreeMap<String, &'a DescriptorProto>,
    enums: BTreeMap<String, &'a EnumDescriptorProto>,
}

impl<'a> RawIndex<'a> {
    pub(super) fn of(pool: &'a DescriptorPool) -> Self {
        let mut index = Self::default();
        for file in pool.files() {
            let package = file.package.as_deref().unwrap_or_default();
            for message in &file.message_type {
                index.add_message(package, message);
            }
            for enumeration in &file.enum_type {
                index.add_enum(package, enumeration);
            }
        }
        index
    }

    fn add_message(&mut self, scope: &str, message: &'a DescriptorProto) {
        let name = join(scope, message.name.as_deref().unwrap_or_default());
        for nested in &message.nested_type {
            self.add_message(&name, nested);
        }
        for enumeration in &message.enum_type {
            self.add_enum(&name, enumeration);
        }
        self.messages.insert(name, message);
    }

    fn add_enum(&mut self, scope: &str, enumeration: &'a EnumDescriptorProto) {
        let name = join(scope, enumeration.name.as_deref().unwrap_or_default());
        self.enums.insert(name, enumeration);
    }

    /// The reservations of the message `name`; none when the index does not hold it.
    pub(super) fn message_reservations(&self, name: &str) -> Reservations {
        self.messages
            .get(name)
            .map_or_default(|message| Reservations::of_message(message))
    }

    /// The reservations of the enum `name`; none when the index does not hold it.
    pub(super) fn enum_reservations(&self, name: &str) -> Reservations {
        self.enums
            .get(name)
            .map_or_default(|enumeration| Reservations::of_enum(enumeration))
    }
}

fn join(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        name.to_owned()
    } else {
        format!("{scope}.{name}")
    }
}
