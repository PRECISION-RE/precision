//! The name grammar of the family-layout derived tables.
//!
//! A family table is named by its role and its generation: `<role>-g<generation>`, where the generation is the
//! canonical decimal spelling of a positive `u64` (no sign, no leading zero, no separator). The legacy row shape
//! names a role without a suffix. One parser and one formatter serve every reader and writer of these names, so
//! no two spellings of one table exist, and a name that starts like a derived table but is not one of the
//! spellings above is a reserved name the store refuses.

use std::fmt::Write;
use std::num::NonZeroU64;

const GENERATION_MARKER: &str = "-g";

/// The six roles of the derived tables. Each role names one table of the family layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum FamilyRole {
    /// Catalog root: incarnation, revision, namespace count and cumulative bytes.
    Catalog,
    /// One header row per namespace.
    Namespaces,
    /// Item rows of every namespace.
    Items,
    /// Owners index: claim, then namespace.
    Owners,
    /// Element index: element, then namespace, then claim.
    Elements,
    /// Producing whole-run capacities.
    Attestations,
}

macro_rules! family_role_names {
    ($($role:ident => $name:literal),+ $(,)?) => {
        /// The bare legacy name and prefix of the canonical family name.
        pub(crate) const fn name(self) -> &'static str {
            match self {
                $(Self::$role => $name,)+
            }
        }

        /// The canonical spelling already known for the initial generation.
        pub(crate) const fn first_generation_name(self) -> &'static str {
            match self {
                $(Self::$role => concat!($name, "-g1"),)+
            }
        }
    };
}

impl FamilyRole {
    /// Every role, in the order the classifier reports them.
    pub(crate) const ALL: [Self; 6] = [
        Self::Catalog,
        Self::Namespaces,
        Self::Items,
        Self::Owners,
        Self::Elements,
        Self::Attestations,
    ];

    family_role_names! {
        Catalog => "derived-catalog",
        Namespaces => "derived-namespaces",
        Items => "derived-items",
        Owners => "derived-owners",
        Elements => "derived-elements",
        Attestations => "derived-attestations",
    }
}

/// The generation of a family: a positive `u64`, numbered from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FamilyGeneration(NonZeroU64);

impl FamilyGeneration {
    /// The first generation, the one every family table of this build is named for.
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    /// The generation with the given number.
    pub const fn new(number: NonZeroU64) -> Self {
        Self(number)
    }

    /// The generation number.
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

/// The exact name of the table of `role` in `generation`: the one formatter of family names.
#[cfg(test)]
pub(crate) fn family_table_name(role: FamilyRole, generation: FamilyGeneration) -> String {
    let mut name = String::with_capacity(family_table_name_length(role, generation));
    write_family_table_name(&mut name, role, generation);
    name
}

/// Exact UTF-8 bytes in the canonical table name.
pub(crate) fn family_table_name_length(role: FamilyRole, generation: FamilyGeneration) -> usize {
    role.name().len() + GENERATION_MARKER.len() + generation.get().ilog10() as usize + 1
}

/// Writes the canonical name into the caller's destination.
#[expect(
    clippy::expect_used,
    reason = "formatting into a string has no failure"
)]
pub(crate) fn write_family_table_name(
    name: &mut String,
    role: FamilyRole,
    generation: FamilyGeneration,
) {
    write!(
        name,
        "{}{}{}",
        role.name(),
        GENERATION_MARKER,
        generation.get()
    )
    .expect("writing to a String cannot fail");
}

/// What a table name says about the derived layout of a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DerivedTableName {
    /// Not a derived table of any role.
    Foreign,
    /// The legacy row shape's name of a role.
    Legacy(FamilyRole),
    /// The family name of a role in a generation.
    Family {
        /// The role the table holds.
        role: FamilyRole,
        /// The generation the table belongs to.
        generation: FamilyGeneration,
    },
    /// A role name followed by a suffix that is not a canonical family suffix: reserved, and refused.
    Reserved(FamilyRole),
}

/// Classifies a table name by the one grammar of derived names.
///
/// A name is a derived name of a role when it equals the role name or continues it with `-`. The continuation
/// `-g<digits>` with canonical digits is a family name; any other continuation is reserved.
pub(crate) fn classify_table_name(name: &str) -> DerivedTableName {
    for role in FamilyRole::ALL {
        let Some(rest) = name.strip_prefix(role.name()) else {
            continue;
        };
        if rest.is_empty() {
            return DerivedTableName::Legacy(role);
        }
        let Some(suffix) = rest.strip_prefix('-') else {
            continue;
        };
        return match suffix.strip_prefix('g').and_then(canonical_generation) {
            Some(generation) => DerivedTableName::Family { role, generation },
            None => DerivedTableName::Reserved(role),
        };
    }
    DerivedTableName::Foreign
}

/// The generation spelled by `digits`, when those digits are its one canonical spelling.
fn canonical_generation(digits: &str) -> Option<FamilyGeneration> {
    let canonical = digits.starts_with(|first: char| first.is_ascii_digit() && first != '0')
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    if !canonical {
        return None;
    }
    let number = digits.parse::<u64>().ok().and_then(NonZeroU64::new)?;
    Some(FamilyGeneration::new(number))
}

#[cfg(test)]
mod tests {
    use super::{
        DerivedTableName, FamilyGeneration, FamilyRole, classify_table_name, family_table_name,
    };
    use crate::derived::{
        DERIVED_ATTESTATIONS_TABLE, DERIVED_CATALOG_TABLE, LEGACY_DERIVED_ATTESTATIONS_TABLE,
        LEGACY_DERIVED_CATALOG_TABLE, LEGACY_DERIVED_ELEMENTS_TABLE, LEGACY_DERIVED_ITEMS_TABLE,
        LEGACY_DERIVED_NAMESPACES_TABLE, LEGACY_DERIVED_OWNERS_TABLE,
    };
    use std::num::NonZeroU64;

    fn generation(number: u64) -> FamilyGeneration {
        FamilyGeneration::new(NonZeroU64::new(number).unwrap())
    }

    #[test]
    fn the_first_generation_spells_the_names_the_first_build_wrote() {
        let pairs = [
            (FamilyRole::Catalog, DERIVED_CATALOG_TABLE.as_str()),
            (FamilyRole::Namespaces, "derived-namespaces-g1"),
            (FamilyRole::Items, "derived-items-g1"),
            (FamilyRole::Owners, "derived-owners-g1"),
            (FamilyRole::Elements, "derived-elements-g1"),
            (
                FamilyRole::Attestations,
                DERIVED_ATTESTATIONS_TABLE.as_str(),
            ),
        ];
        for (role, constant) in pairs {
            assert_eq!(role.first_generation_name(), constant);
            assert_eq!(
                family_table_name(role, FamilyGeneration::FIRST),
                constant,
                "the first generation of {role:?} is the name of its constant"
            );
        }
    }

    #[test]
    fn each_legacy_constant_is_the_bare_role_name() {
        let pairs = [
            (FamilyRole::Catalog, LEGACY_DERIVED_CATALOG_TABLE.as_str()),
            (
                FamilyRole::Namespaces,
                LEGACY_DERIVED_NAMESPACES_TABLE.as_str(),
            ),
            (FamilyRole::Items, LEGACY_DERIVED_ITEMS_TABLE.as_str()),
            (FamilyRole::Owners, LEGACY_DERIVED_OWNERS_TABLE.as_str()),
            (FamilyRole::Elements, LEGACY_DERIVED_ELEMENTS_TABLE.as_str()),
            (
                FamilyRole::Attestations,
                LEGACY_DERIVED_ATTESTATIONS_TABLE.as_str(),
            ),
        ];
        for (role, constant) in pairs {
            assert_eq!(role.name(), constant);
            assert_eq!(
                classify_table_name(constant),
                DerivedTableName::Legacy(role)
            );
        }
    }

    #[test]
    fn every_formatted_family_name_parses_back_to_its_role_and_generation() {
        for role in FamilyRole::ALL {
            for number in [1, 2, 9, 10, 99, 100, u64::MAX] {
                let name = family_table_name(role, generation(number));
                assert_eq!(
                    classify_table_name(&name),
                    DerivedTableName::Family {
                        role,
                        generation: generation(number),
                    },
                    "{name} parses back"
                );
            }
        }
    }

    #[test]
    fn a_non_canonical_suffix_is_reserved_and_never_read_as_a_generation() {
        let spellings = [
            "derived-items-g",
            "derived-items-g0",
            "derived-items-g01",
            "derived-items-g+1",
            "derived-items-g-1",
            "derived-items-g1_0",
            "derived-items-g1 ",
            "derived-items-G1",
            "derived-items-1",
            "derived-items-",
            "derived-items-foo",
            "derived-items-g18446744073709551616",
            "derived-items-g\u{0661}",
        ];
        for name in spellings {
            assert_eq!(
                classify_table_name(name),
                DerivedTableName::Reserved(FamilyRole::Items),
                "{name:?} is reserved"
            );
        }
    }

    #[test]
    fn a_name_that_only_starts_like_a_role_is_foreign() {
        for name in [
            "derived-itemsx",
            "derived-item",
            "derived",
            "",
            "state",
            "other-g1",
        ] {
            assert_eq!(
                classify_table_name(name),
                DerivedTableName::Foreign,
                "{name:?}"
            );
        }
    }

    #[test]
    fn the_largest_generation_round_trips() {
        assert_eq!(
            classify_table_name("derived-catalog-g18446744073709551615"),
            DerivedTableName::Family {
                role: FamilyRole::Catalog,
                generation: generation(u64::MAX),
            }
        );
    }
}
