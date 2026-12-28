//! A generic source declaration validates its stored bytes like its concrete owned form.

use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, ops::ControlFlow};

#[path = "support/source_reference.rs"]
mod source_reference;
use source_reference::Reference;

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = GenericSourceView)]
#[wire_source(error = GenericSourceError, buffered_error = GenericSourceBufferedError)]
struct GenericSource<T> {
    value: T,
}

#[test]
fn generic_source_declaration_accepts_the_owned_shape() {
    let bytes = br#"{"value":7}"#;
    let owned: GenericSource<u16> = serde_json::from_slice(bytes).unwrap();
    assert_eq!(owned, GenericSource { value: 7 });
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document
        .with_model::<GenericSource<u16>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
    let buffered = document
        .with_model::<Reference<GenericSource<u16>>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(buffered, Projection::Completed);
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = UnusedParameterSourceView)]
#[wire_source(
    error = UnusedParameterSourceError,
    buffered_error = UnusedParameterSourceBufferedError
)]
struct UnusedParameterSource<T> {
    value: u16,
    #[serde(skip)]
    marker: std::marker::PhantomData<T>,
}

#[test]
fn unused_declared_parameter_decodes_through_a_phantom_marker() {
    let bytes = br#"{"value":7}"#;
    let owned: UnusedParameterSource<u8> = serde_json::from_slice(bytes).unwrap();
    assert_eq!(owned.value, 7);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document
        .with_model::<UnusedParameterSource<u8>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
}

#[derive(Debug, WireModel, WireSource)]
#[wire(view = FixedWidthSourceView)]
#[wire_source(
    error = FixedWidthSourceError,
    buffered_error = FixedWidthSourceBufferedError
)]
struct FixedWidthSource<const N: usize> {
    value: [u8; N],
}

#[test]
fn const_parameter_source_accepts_exactly_its_length() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let exact = SourceDocument::parse(br#"{"value":[1,2]}"#, &memory).unwrap();
    let outcome = exact
        .with_model::<FixedWidthSource<2>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
    for bytes in [
        br#"{"value":[1,2,3]}"#.as_slice(),
        br#"{"value":[1]}"#.as_slice(),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let refused = document.with_model::<FixedWidthSource<2>, Infallible>(&mut |_| {
            panic!("refused length must not be delivered")
        });
        assert!(refused.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = LifetimeMarkedSourceView)]
#[wire_source(
    error = LifetimeMarkedSourceError,
    buffered_error = LifetimeMarkedSourceBufferedError
)]
struct LifetimeMarkedSource<'a> {
    value: u16,
    #[serde(skip)]
    marker: std::marker::PhantomData<&'a ()>,
}

#[test]
fn lifetime_parameter_marked_by_phantom_source_accepts_the_owned_shape() {
    let bytes = br#"{"value":7}"#;
    let owned: LifetimeMarkedSource<'static> = serde_json::from_slice(bytes).unwrap();
    assert_eq!(owned.value, 7);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document
        .with_model::<LifetimeMarkedSource<'static>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = TransparentSourceView)]
#[wire_source(
    error = TransparentSourceError,
    buffered_error = TransparentSourceBufferedError
)]
struct TransparentSource<T>(T);

#[test]
fn generic_newtype_source_validates_its_field_as_the_owned_shape_does() {
    let bytes = b"7";
    let owned: TransparentSource<u16> = serde_json::from_slice(bytes).unwrap();
    assert_eq!(owned, TransparentSource(7));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document
        .with_model::<TransparentSource<u16>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
    let buffered = document
        .with_model::<Reference<TransparentSource<u16>>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(buffered, Projection::Completed);
    let refused = SourceDocument::parse(br#""x""#, &memory).unwrap();
    assert!(
        refused
            .with_model::<TransparentSource<u16>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            })
            .is_err()
    );
}

#[test]
fn generic_source_declaration_refuses_a_value_the_owned_shape_refuses() {
    let bytes = br#"{"value":"not a number"}"#;
    assert!(serde_json::from_slice::<GenericSource<u16>>(bytes).is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let refused = document.with_model::<GenericSource<u16>, Infallible>(&mut |_| {
        panic!("refused value must not be delivered")
    });
    assert!(refused.is_err());
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[wire_source(error = GenericExternalEnumError)]
enum GenericExternalEnum<T> {
    Number(T),
    Pair { value: T, count: u8 },
    Empty,
}

#[test]
fn generic_external_enum_source_accepts_each_owned_variant_shape() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"Number":7}"#.as_slice(),
            GenericExternalEnum::<u16>::Number(7),
        ),
        (
            br#"{"Pair":{"value":7,"count":1}}"#.as_slice(),
            GenericExternalEnum::<u16>::Pair { value: 7, count: 1 },
        ),
        (br#""Empty""#.as_slice(), GenericExternalEnum::<u16>::Empty),
    ] {
        assert_eq!(
            serde_json::from_slice::<GenericExternalEnum<u16>>(bytes).unwrap(),
            expected
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let outcome = document
            .with_model::<GenericExternalEnum<u16>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(outcome, Projection::Completed);
    }
}

#[test]
fn generic_external_enum_source_refuses_what_the_owned_shape_refuses() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"Number":"x"}"#.as_slice(),
        br#"{"Pair":{"value":"x","count":1}}"#.as_slice(),
        br#"{"Number":7,"Empty":null}"#.as_slice(),
        br#""Missing""#.as_slice(),
    ] {
        assert!(
            serde_json::from_slice::<GenericExternalEnum<u16>>(bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let refused = document.with_model::<GenericExternalEnum<u16>, Infallible>(&mut |_| {
            panic!("refused value must not be delivered")
        });
        assert!(refused.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[wire_source(error = UnusedParameterEnumError)]
enum UnusedParameterEnum<T> {
    Count(u8),
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<T>,
    },
}

#[test]
fn unused_declared_enum_parameter_decodes_through_a_phantom_marker() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"Count":7}"#.as_slice(),
            UnusedParameterEnum::<u8>::Count(7),
        ),
        (
            br#"{"Named":{"value":7}}"#.as_slice(),
            UnusedParameterEnum::<u8>::Named {
                value: 7,
                marker: std::marker::PhantomData,
            },
        ),
    ] {
        assert_eq!(
            serde_json::from_slice::<UnusedParameterEnum<u8>>(bytes).unwrap(),
            expected
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let outcome = document
            .with_model::<UnusedParameterEnum<u8>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(outcome, Projection::Completed);
    }
    let refused = SourceDocument::parse(br#"{"Named":{"value":"x"}}"#, &memory).unwrap();
    assert!(
        refused
            .with_model::<UnusedParameterEnum<u8>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            })
            .is_err()
    );
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[wire_source(error = LifetimeEnumError)]
enum LifetimeEnum<'a> {
    Count(u8),
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<&'a ()>,
    },
}

#[test]
fn lifetime_parameter_enum_source_accepts_the_owned_shape() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"Named":{"value":7}}"#;
    let owned: LifetimeEnum<'static> = serde_json::from_slice(bytes).unwrap();
    assert_eq!(
        owned,
        LifetimeEnum::Named {
            value: 7,
            marker: std::marker::PhantomData,
        }
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document
        .with_model::<LifetimeEnum<'static>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(outcome, Projection::Completed);
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[wire_source(
    error = BufferedExternalEnumError,
    buffered_error = BufferedExternalEnumBufferedError
)]
enum BufferedExternalEnum<T> {
    Number(T),
    Pair { value: T, count: u8 },
    Empty,
}

#[test]
fn buffered_external_enum_source_validates_as_the_owned_shape_does() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"Number":7}"#.as_slice(),
            BufferedExternalEnum::<u16>::Number(7),
        ),
        (
            br#"{"Pair":{"value":7,"count":1}}"#.as_slice(),
            BufferedExternalEnum::<u16>::Pair { value: 7, count: 1 },
        ),
        (br#""Empty""#.as_slice(), BufferedExternalEnum::<u16>::Empty),
    ] {
        assert_eq!(
            serde_json::from_slice::<BufferedExternalEnum<u16>>(bytes).unwrap(),
            expected
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let outcome = document
            .with_model::<Reference<BufferedExternalEnum<u16>>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(outcome, Projection::Completed);
    }
}

#[test]
fn buffered_external_enum_source_refuses_what_the_owned_shape_refuses() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"Number":"x"}"#.as_slice(),
        br#"{"Pair":{"value":"x","count":1}}"#.as_slice(),
        br#"{"Number":7,"Empty":null}"#.as_slice(),
        br#""Missing""#.as_slice(),
    ] {
        assert!(
            serde_json::from_slice::<BufferedExternalEnum<u16>>(bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let refused =
            document.with_model::<Reference<BufferedExternalEnum<u16>>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            });
        assert!(refused.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind")]
#[wire_source(
    error = GenericInternalEnumError,
    buffered_error = GenericInternalEnumBufferedError
)]
enum GenericInternalEnum<T> {
    Plain,
    Named { value: T, count: u8 },
}

#[test]
fn generic_internal_enum_source_validates_as_the_owned_shape_does() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"kind":"Plain"}"#.as_slice(),
            GenericInternalEnum::<u16>::Plain,
        ),
        (
            br#"{"kind":"Named","value":7,"count":1}"#.as_slice(),
            GenericInternalEnum::<u16>::Named { value: 7, count: 1 },
        ),
    ] {
        assert_eq!(
            serde_json::from_slice::<GenericInternalEnum<u16>>(bytes).unwrap(),
            expected
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let direct = document
            .with_model::<GenericInternalEnum<u16>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(direct, Projection::Completed);
        let buffered = document
            .with_model::<Reference<GenericInternalEnum<u16>>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(buffered, Projection::Completed);
    }
}

#[test]
fn generic_internal_enum_source_refuses_what_the_owned_shape_refuses() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"Named","value":"x","count":1}"#.as_slice(),
        br#"{"kind":"Named","count":1}"#.as_slice(),
        br#"{"kind":"Missing"}"#.as_slice(),
        br#"{"count":1}"#.as_slice(),
    ] {
        assert!(
            serde_json::from_slice::<GenericInternalEnum<u16>>(bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let direct = document.with_model::<GenericInternalEnum<u16>, Infallible>(&mut |_| {
            panic!("refused value must not be delivered")
        });
        assert!(direct.is_err(), "{}", String::from_utf8_lossy(bytes));
        let buffered =
            document.with_model::<Reference<GenericInternalEnum<u16>>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            });
        assert!(buffered.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind")]
#[wire_source(
    error = UnusedInternalEnumError,
    buffered_error = UnusedInternalEnumBufferedError
)]
enum UnusedInternalEnum<T> {
    Plain,
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<T>,
    },
}

#[test]
fn unused_declared_internal_enum_parameter_decodes_through_a_phantom_marker() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Named","value":7}"#;
    assert_eq!(
        serde_json::from_slice::<UnusedInternalEnum<u8>>(bytes).unwrap(),
        UnusedInternalEnum::<u8>::Named {
            value: 7,
            marker: std::marker::PhantomData,
        }
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let direct = document
        .with_model::<UnusedInternalEnum<u8>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(direct, Projection::Completed);
    let buffered = document
        .with_model::<Reference<UnusedInternalEnum<u8>>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(buffered, Projection::Completed);
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind")]
#[wire_source(
    error = LifetimeInternalEnumError,
    buffered_error = LifetimeInternalEnumBufferedError
)]
enum LifetimeInternalEnum<'a> {
    Plain,
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<&'a ()>,
    },
}

#[test]
fn lifetime_parameter_internal_enum_source_accepts_the_owned_shape() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Named","value":7}"#;
    assert_eq!(
        serde_json::from_slice::<LifetimeInternalEnum<'static>>(bytes).unwrap(),
        LifetimeInternalEnum::Named {
            value: 7,
            marker: std::marker::PhantomData,
        }
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let direct = document
        .with_model::<LifetimeInternalEnum<'static>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(direct, Projection::Completed);
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(
    error = GenericAdjacentEnumError,
    buffered_error = GenericAdjacentEnumBufferedError
)]
enum GenericAdjacentEnum<T> {
    Plain,
    Single(T),
    Named { value: T, count: u8 },
}

#[test]
fn generic_adjacent_enum_source_validates_as_the_owned_shape_does() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"kind":"Plain"}"#.as_slice(),
            GenericAdjacentEnum::<u16>::Plain,
        ),
        (
            br#"{"kind":"Single","value":7}"#.as_slice(),
            GenericAdjacentEnum::<u16>::Single(7),
        ),
        (
            br#"{"kind":"Named","value":{"value":7,"count":1}}"#.as_slice(),
            GenericAdjacentEnum::<u16>::Named { value: 7, count: 1 },
        ),
    ] {
        assert_eq!(
            serde_json::from_slice::<GenericAdjacentEnum<u16>>(bytes).unwrap(),
            expected
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let direct = document
            .with_model::<GenericAdjacentEnum<u16>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(direct, Projection::Completed);
        let buffered = document
            .with_model::<Reference<GenericAdjacentEnum<u16>>, Infallible>(&mut |_| {
                Ok(ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(buffered, Projection::Completed);
    }
}

#[test]
fn generic_adjacent_enum_source_refuses_what_the_owned_shape_refuses() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"Single","value":"x"}"#.as_slice(),
        br#"{"kind":"Named","value":{"value":"x","count":1}}"#.as_slice(),
        br#"{"kind":"Missing","value":1}"#.as_slice(),
        br#"{"value":1}"#.as_slice(),
    ] {
        assert!(
            serde_json::from_slice::<GenericAdjacentEnum<u16>>(bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let direct = document.with_model::<GenericAdjacentEnum<u16>, Infallible>(&mut |_| {
            panic!("refused value must not be delivered")
        });
        assert!(direct.is_err(), "{}", String::from_utf8_lossy(bytes));
        let buffered =
            document.with_model::<Reference<GenericAdjacentEnum<u16>>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            });
        assert!(buffered.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(
    error = UnusedAdjacentEnumError,
    buffered_error = UnusedAdjacentEnumBufferedError
)]
enum UnusedAdjacentEnum<T> {
    Plain,
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<T>,
    },
}

#[test]
fn unused_declared_adjacent_enum_parameter_decodes_through_a_phantom_marker() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Named","value":{"value":7}}"#;
    assert_eq!(
        serde_json::from_slice::<UnusedAdjacentEnum<u8>>(bytes).unwrap(),
        UnusedAdjacentEnum::<u8>::Named {
            value: 7,
            marker: std::marker::PhantomData,
        }
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let direct = document
        .with_model::<UnusedAdjacentEnum<u8>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(direct, Projection::Completed);
    let buffered = document
        .with_model::<Reference<UnusedAdjacentEnum<u8>>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(buffered, Projection::Completed);
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(
    error = LifetimeAdjacentEnumError,
    buffered_error = LifetimeAdjacentEnumBufferedError
)]
enum LifetimeAdjacentEnum<'a> {
    Plain,
    Named {
        value: u16,
        #[serde(skip)]
        marker: std::marker::PhantomData<&'a ()>,
    },
}

#[test]
fn lifetime_parameter_adjacent_enum_source_accepts_the_owned_shape() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Named","value":{"value":7}}"#;
    assert_eq!(
        serde_json::from_slice::<LifetimeAdjacentEnum<'static>>(bytes).unwrap(),
        LifetimeAdjacentEnum::Named {
            value: 7,
            marker: std::marker::PhantomData,
        }
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let direct = document
        .with_model::<LifetimeAdjacentEnum<'static>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(direct, Projection::Completed);
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(
    error = GenericAdjacentTupleError,
    buffered_error = GenericAdjacentTupleBufferedError
)]
enum GenericAdjacentTuple<T> {
    Plain,
    Pair(T, u8),
}

#[derive(Debug, PartialEq, Deserialize, WireSource)]
#[serde(tag = "kind", content = "value")]
#[wire_source(error = AdjacentTupleError, buffered_error = AdjacentTupleBufferedError)]
enum AdjacentTuple {
    Plain,
    Pair(u16, u8),
}

#[test]
fn adjacent_tuple_payload_validates_as_the_owned_shape_does() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Pair","value":[7,1]}"#;
    assert_eq!(
        serde_json::from_slice::<GenericAdjacentTuple<u16>>(bytes).unwrap(),
        GenericAdjacentTuple::Pair(7, 1)
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let direct = document
        .with_model::<GenericAdjacentTuple<u16>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap();
    assert_eq!(direct, Projection::Completed);
    let buffered = document
        .with_model::<Reference<GenericAdjacentTuple<u16>>, Infallible>(&mut |_| {
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
    assert_eq!(buffered, Projection::Completed);
    assert_eq!(
        serde_json::from_slice::<AdjacentTuple>(bytes).unwrap(),
        AdjacentTuple::Pair(7, 1)
    );
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<AdjacentTuple, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}

#[test]
fn adjacent_tuple_payload_refuses_what_the_owned_shape_refuses() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"Pair","value":[7]}"#.as_slice(),
        br#"{"kind":"Pair","value":[7,1,2]}"#.as_slice(),
        br#"{"kind":"Pair","value":["x",1]}"#.as_slice(),
        br#"{"kind":"Pair","value":{"0":7,"1":1}}"#.as_slice(),
    ] {
        assert!(
            serde_json::from_slice::<GenericAdjacentTuple<u16>>(bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let direct = document.with_model::<GenericAdjacentTuple<u16>, Infallible>(&mut |_| {
            panic!("refused value must not be delivered")
        });
        assert!(direct.is_err(), "{}", String::from_utf8_lossy(bytes));
        let buffered =
            document.with_model::<Reference<GenericAdjacentTuple<u16>>, Infallible>(&mut |_| {
                panic!("refused value must not be delivered")
            });
        assert!(buffered.is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}
