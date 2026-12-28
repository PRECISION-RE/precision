use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{AddressElement, Element};
use precision_types::TypeId;

use super::error::EntityPathError;
use crate::constants::{
    ENTITIES_DIRECTORY, ENTITY_FILE_ADDRESS_BITS, ENTITY_FILE_HEX_DIGITS, ENTITY_SHARD_HEX_DIGITS,
    FILE_IMAGE_DIRECTORY, JSON_LINES_FILE_EXTENSION, PATH_SEPARATOR, PROJECT_DIRECTORY,
    RUNTIME_IMAGE_DIRECTORY, TYPES_DIRECTORY,
};

/// Path of the entity file of one element, relative to the project root.
///
/// Address paths retain input, stage and address shards.
/// Semantic type paths carry their address-independent identity.
/// Parsing accepts only these project-relative grammars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityPath(Element);

impl EntityPath {
    /// Path of the entity file of `element`.
    #[must_use]
    pub const fn for_element(element: Element) -> Self {
        Self(element)
    }

    /// Element the entity file is about.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.0
    }

    /// The path, components joined by `/` whatever the operating system.
    #[must_use]
    pub fn relative_path(&self) -> String {
        match self.0 {
            Element::Address(element) => Self::address_path(element),
            Element::Type { type_id } => format!(
                "{PROJECT_DIRECTORY}{PATH_SEPARATOR}{TYPES_DIRECTORY}{PATH_SEPARATOR}{type_id}.{JSON_LINES_FILE_EXTENSION}"
            ),
        }
    }

    fn address_path(element: AddressElement) -> String {
        let (stage, address) = Self::spell(element);
        let input = element.input();
        let shard = address >> ENTITY_FILE_ADDRESS_BITS;
        let file = address & ((1_u64 << ENTITY_FILE_ADDRESS_BITS) - 1);
        let separator = PATH_SEPARATOR;
        let shard_digits = ENTITY_SHARD_HEX_DIGITS;
        let file_digits = ENTITY_FILE_HEX_DIGITS;
        format!(
            "{PROJECT_DIRECTORY}{separator}{ENTITIES_DIRECTORY}{separator}{input}{separator}{stage}{separator}{shard:0shard_digits$x}{separator}{file:0file_digits$x}.{JSON_LINES_FILE_EXTENSION}"
        )
    }

    /// Reads a project-relative path whose components are joined by `/`.
    ///
    /// # Errors
    ///
    /// [`EntityPathError`] naming the component that does not follow the grammar of an entity path.
    pub fn parse(relative: &str) -> Result<Self, EntityPathError> {
        let components: Vec<&str> = relative.split(PATH_SEPARATOR).collect();
        if let [project, types, file] = components.as_slice()
            && *project == PROJECT_DIRECTORY
            && *types == TYPES_DIRECTORY
        {
            let extension = format!(".{JSON_LINES_FILE_EXTENSION}");
            let identity = file.strip_suffix(extension.as_str()).ok_or_else(|| {
                EntityPathError::TypeFileExtension {
                    component: (*file).to_owned(),
                }
            })?;
            let type_id =
                identity
                    .parse::<TypeId>()
                    .map_err(|source| EntityPathError::TypeIdentity {
                        component: (*file).to_owned(),
                        source,
                    })?;
            return Ok(Self(Element::Type { type_id }));
        }
        let [project, entities, input, stage, shard, file] = components.as_slice() else {
            return Err(EntityPathError::NotAnEntityPath {
                path: relative.to_owned(),
            });
        };
        if *project != PROJECT_DIRECTORY || *entities != ENTITIES_DIRECTORY {
            return Err(EntityPathError::NotAnEntityPath {
                path: relative.to_owned(),
            });
        }
        let input =
            input
                .parse::<InputIdentity>()
                .map_err(|_| EntityPathError::MalformedInput {
                    component: (*input).to_owned(),
                })?;
        let shard_bits = Self::hex_value(shard, ENTITY_SHARD_HEX_DIGITS).ok_or_else(|| {
            EntityPathError::MalformedShard {
                component: (*shard).to_owned(),
            }
        })?;
        let extension = format!(".{JSON_LINES_FILE_EXTENSION}");
        let file_bits = file
            .strip_suffix(extension.as_str())
            .and_then(|name| Self::hex_value(name, ENTITY_FILE_HEX_DIGITS))
            .ok_or_else(|| EntityPathError::MalformedFileName {
                component: (*file).to_owned(),
            })?;
        let address = (shard_bits << ENTITY_FILE_ADDRESS_BITS) | file_bits;
        let element = match *stage {
            FILE_IMAGE_DIRECTORY => {
                Element::new(input, StageAddress::FileImage(FileOffset::new(address)))
            }
            RUNTIME_IMAGE_DIRECTORY => Element::new(
                input,
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ),
            other => {
                return Err(EntityPathError::UnknownStage {
                    stage: other.to_owned(),
                });
            }
        };
        Ok(Self(element))
    }

    fn spell(element: AddressElement) -> (&'static str, u64) {
        match element.address() {
            StageAddress::FileImage(offset) => (FILE_IMAGE_DIRECTORY, offset.get()),
            StageAddress::RuntimeImage(address) => (RUNTIME_IMAGE_DIRECTORY, address.get()),
        }
    }

    /// Value of exactly `digits` lowercase hexadecimal digits, `None` for any other text.
    fn hex_value(text: &str, digits: usize) -> Option<u64> {
        let well_formed = text.len() == digits
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if well_formed {
            u64::from_str_radix(text, 16).ok()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::Element;
    use proptest::prelude::*;

    use super::{EntityPath, EntityPathError};

    fn input() -> InputIdentity {
        InputIdentity::of_content(b"the analysed image")
    }

    fn runtime(address: u64) -> Element {
        Element::new(
            input(),
            StageAddress::RuntimeImage(VirtualAddress::new(address)),
        )
    }

    fn path_in(input: InputIdentity, rest: &str) -> String {
        format!("precision/entities/{input}/{rest}")
    }

    #[test]
    fn a_runtime_address_spells_its_input_stage_shard_and_file() {
        assert_eq!(
            EntityPath::for_element(runtime(0x0040_1000)).relative_path(),
            path_in(input(), "runtime_image/000000000040/1000.jsonl")
        );
    }

    #[test]
    fn independent_type_paths_are_canonical_and_cannot_escape_their_directory() {
        let type_id: precision_types::TypeId = "01".repeat(32).parse().unwrap();
        let element = Element::Type { type_id };
        let path = EntityPath::for_element(element);
        let text = format!("precision/types/{type_id}.jsonl");
        assert_eq!(path.relative_path(), text);
        assert_eq!(EntityPath::parse(&text), Ok(path));
        assert_eq!(
            super::super::ProjectFile::classify(&text),
            Ok(super::super::ProjectFile::Entity(path))
        );
        for malformed in [
            "precision/types/../a.jsonl".to_owned(),
            format!(
                "precision/types/{}.jsonl",
                type_id.to_string().to_uppercase().replace('1', "A")
            ),
            format!("precision/types/{type_id}.jsonl/extra"),
            format!("precision/types/{type_id}.json"),
            format!("other/types/{type_id}.jsonl"),
            "precision/types/.jsonl".to_owned(),
        ] {
            assert!(EntityPath::parse(&malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn a_file_offset_lives_under_the_file_image_stage() {
        let element = Element::new(input(), StageAddress::FileImage(FileOffset::new(0x1_0400)));
        assert_eq!(
            EntityPath::for_element(element).relative_path(),
            path_in(input(), "file_image/000000000001/0400.jsonl")
        );
    }

    #[test]
    fn the_same_address_of_two_inputs_lives_in_two_directories() {
        let address = StageAddress::RuntimeImage(VirtualAddress::new(0x1000));
        let here = EntityPath::for_element(Element::new(input(), address)).relative_path();
        let there = EntityPath::for_element(Element::new(InputIdentity::of_content(b"b"), address))
            .relative_path();
        assert_ne!(here, there);
    }

    #[test]
    fn the_highest_address_has_a_path_that_parses_back() {
        let element = runtime(u64::MAX);
        let path = EntityPath::for_element(element).relative_path();
        assert_eq!(EntityPath::parse(&path).unwrap().element(), element);
    }

    #[test]
    fn paths_that_leave_the_grammar_are_refused() {
        let rest = "runtime_image/000000000040/1000.jsonl";
        let identity = input();
        for path in [
            String::new(),
            "precision/entities".to_owned(),
            path_in(identity, &format!("{rest}/extra")),
            "precision/entities/runtime_image/000000000040/1000.jsonl".to_owned(),
            format!("../precision/entities/{identity}/{rest}"),
            format!("precision/entities/../{identity}/{rest}"),
            format!("other/entities/{identity}/{rest}"),
            format!("precision/elsewhere/{identity}/{rest}"),
            format!("precision\\entities\\{identity}\\runtime_image\\000000000040\\1000.jsonl"),
        ] {
            assert!(
                matches!(
                    EntityPath::parse(&path),
                    Err(EntityPathError::NotAnEntityPath { .. })
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn a_component_that_is_not_an_input_identity_is_refused() {
        let upper = input().to_string().to_uppercase();
        for component in ["..", "runtime_image", "", &upper, "e3b0c442"] {
            let path =
                format!("precision/entities/{component}/runtime_image/000000000040/1000.jsonl");
            assert_eq!(
                EntityPath::parse(&path),
                Err(EntityPathError::MalformedInput {
                    component: component.to_owned()
                }),
                "{component}"
            );
        }
    }

    #[test]
    fn a_traversal_in_a_component_is_refused() {
        assert!(matches!(
            EntityPath::parse(&path_in(input(), "runtime_image/../1000.jsonl")),
            Err(EntityPathError::MalformedShard { .. })
        ));
        assert!(matches!(
            EntityPath::parse(&path_in(input(), "runtime_image/..//1000.jsonl")),
            Err(EntityPathError::NotAnEntityPath { .. })
        ));
        assert!(matches!(
            EntityPath::parse(&path_in(input(), "runtime_image/............/1000.jsonl")),
            Err(EntityPathError::MalformedShard { .. })
        ));
    }

    #[test]
    fn an_unknown_stage_is_named() {
        assert_eq!(
            EntityPath::parse(&path_in(input(), "heap_image/000000000040/1000.jsonl")),
            Err(EntityPathError::UnknownStage {
                stage: "heap_image".to_owned()
            })
        );
    }

    #[test]
    fn a_shard_or_file_name_with_uppercase_a_sign_or_a_wrong_length_is_refused() {
        for shard in [
            "00000000004F",
            "+00000000040",
            "00000000040",
            "0000000000400",
        ] {
            let path = path_in(input(), &format!("runtime_image/{shard}/1000.jsonl"));
            assert!(
                matches!(
                    EntityPath::parse(&path),
                    Err(EntityPathError::MalformedShard { .. })
                ),
                "{shard}"
            );
        }
        for file in ["10A0.jsonl", "+100.jsonl", "100.jsonl", "1000.json", "1000"] {
            let path = path_in(input(), &format!("runtime_image/000000000040/{file}"));
            assert!(
                matches!(
                    EntityPath::parse(&path),
                    Err(EntityPathError::MalformedFileName { .. })
                ),
                "{file}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_element_has_a_path_that_parses_back_to_it(
            digest in any::<[u8; 32]>(),
            address in any::<u64>(),
            runtime_stage in any::<bool>(),
        ) {
            let identity = InputIdentity::from_digest(digest);
            let element = if runtime_stage {
                Element::new(identity, StageAddress::RuntimeImage(VirtualAddress::new(address)))
            } else {
                Element::new(identity, StageAddress::FileImage(FileOffset::new(address)))
            };
            let path = EntityPath::for_element(element).relative_path();
            prop_assert_eq!(EntityPath::parse(&path).unwrap().element(), element);
        }

        #[test]
        fn paths_order_like_the_elements_they_name(
            left_digest in any::<[u8; 32]>(),
            right_digest in any::<[u8; 32]>(),
            left in any::<u64>(),
            right in any::<u64>(),
        ) {
            let left_element = Element::new(
                InputIdentity::from_digest(left_digest),
                StageAddress::RuntimeImage(VirtualAddress::new(left)),
            );
            let right_element = Element::new(
                InputIdentity::from_digest(right_digest),
                StageAddress::RuntimeImage(VirtualAddress::new(right)),
            );
            let left_path = EntityPath::for_element(left_element).relative_path();
            let right_path = EntityPath::for_element(right_element).relative_path();
            prop_assert_eq!(left_element.cmp(&right_element), left_path.cmp(&right_path));
        }
    }
}
