use precision_types::{
    ArrayExtent, FieldIndex, FieldName, RecordKind, TypeId, TypeKey, TypeName, TypeNamespace,
    TypeShape,
};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn identity(namespace: &str, key: &str) -> TypeId {
    TypeId::from_source(
        &TypeNamespace::new(namespace).unwrap(),
        &TypeKey::new(key).unwrap(),
    )
}

#[test]
fn recursive_forward_types_keep_identity_while_names_and_definitions_evolve() {
    let node = identity("project:user", "node-key");
    let pointer = identity("project:user", "node-pointer-key");
    let other_node = identity("library:other", "node-key");
    let name = TypeName::new("Node").unwrap();
    let definitions = BTreeMap::from([
        (
            node,
            TypeShape::Record {
                category: RecordKind::Structure,
            },
        ),
        (pointer, TypeShape::Pointer { target: node }),
        (
            other_node,
            TypeShape::Record {
                category: RecordKind::Class,
            },
        ),
    ]);
    let next_field = (FieldIndex::new(7), FieldName::new("next").unwrap(), pointer);
    assert_eq!(definitions[&next_field.2].referenced_type(), Some(node));
    assert_ne!(node, other_node);
    assert_eq!(name.as_str(), "Node");
    let renamed = TypeName::new("RenamedNode").unwrap();
    assert_ne!(renamed, name);
    assert_eq!(identity("project:user", "node-key"), node);
    let canonical = serde_json::to_string(&definitions).unwrap();
    let decoded: BTreeMap<TypeId, TypeShape> = serde_json::from_str(&canonical).unwrap();
    assert_eq!(decoded, definitions);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), canonical);
}

#[test]
fn incomplete_enum_and_array_shapes_do_not_require_invented_type_or_extent() {
    let enumeration = TypeShape::Enumeration { underlying: None };
    assert_eq!(enumeration.referenced_type(), None);
    assert_eq!(
        serde_json::to_string(&enumeration).unwrap(),
        r#"{"kind":"enumeration"}"#
    );
    assert_eq!(
        serde_json::from_str::<TypeShape>(r#"{"kind":"enumeration"}"#).unwrap(),
        enumeration
    );
    let array = TypeShape::Array {
        element: identity("test", "forward-type"),
        extent: ArrayExtent::Unknown {},
    };
    assert_eq!(
        array.referenced_type(),
        Some(identity("test", "forward-type"))
    );
}

proptest! {
    #[test]
    fn source_keys_remain_separate_under_framing_and_round_trip(
        namespace in "[a-zA-Z0-9éΩ]{1,48}",
        key in "[a-zA-Z0-9éΩ]{1,48}",
    ) {
        let original = identity(&namespace, &key);
        let changed_scope = identity(&format!("{namespace}:other"), &key);
        let changed_key = identity(&namespace, &format!("{key}:other"));
        prop_assert_ne!(original, changed_scope);
        prop_assert_ne!(original, changed_key);
        prop_assert_eq!(original.to_string().parse::<TypeId>().unwrap(), original);
        prop_assert_eq!(serde_json::from_str::<TypeId>(&serde_json::to_string(&original).unwrap()).unwrap(), original);
    }
}
