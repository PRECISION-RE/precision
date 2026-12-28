//! Static buffered model capability preserves acquired provenance and original causes.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_decimal_integer::DecimalText;
use precision_fixtures::model_projection::{project_buffered_model_source, project_model_source};
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument, SourceError};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, BufferedModelError, BufferedOperationError, BufferedSource, BufferedSourceError,
    BufferedSourceModel, ModelProjectionError, ModelVisitor, Projection, SourceContract,
    SourceModel, SourceNode, project_model_value,
};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

#[test]
fn acquired_root_and_nested_collections_match_complete_owned_emission() {
    let bytes = b"[null,0,65535]";
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<Vec<Option<u16>>>(bytes, &modes);
    source_parity::parity_as::<Buffered<Vec<Option<u16>>>, Vec<Option<u16>>>(bytes, &modes);
    source_parity::parity_as::<Buffered<Option<Vec<String>>>, Option<Vec<String>>>(
        br#"["a\u00e9",""]"#,
        &modes,
    );
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[[1,2]]", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .project(&mut |context, root| {
                let SourceNode::Sequence(sequence) = root else {
                    panic!("outer")
                };
                sequence.visit_element_occurrences(&mut |value| {
                    assert_eq!(
                        project_model_value::<Buffered<Vec<u16>>, _>(context, &value, &mut |_| {
                            effects += 1;
                            ControlFlow::Continue(())
                        })
                        .unwrap(),
                        Projection::Completed
                    );
                    ControlFlow::Continue(())
                })
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[derive(Debug)]
struct MarkerOnly;
impl SourceModel for MarkerOnly {
    type Error = Infallible;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Buffered;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match *source {}
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("marker cannot invoke direct fallback")
    }
}

#[test]
fn raw_nodes_and_marker_alone_cannot_claim_buffered_operations() {
    let mut effects = 0;
    assert!(matches!(
        project_model_source::<Buffered<u16>>(
            &::precision_wire_model::SourceContext::refusing(),
            SourceNode::Number("7"),
            &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            }
        )
        .unwrap_err(),
        ModelProjectionError::Acquisition {
            source: BufferedSourceError::Acquisition(
                precision_wire_model::BufferedAcquisitionError::UnacquiredNode
            )
        }
    ));
    assert!(matches!(
        <Buffered<u16> as SourceModel>::with_source(
            &precision_wire_model::ModelOperation::raw(
                &::precision_wire_model::SourceContext::refusing()
            ),
            SourceNode::Number("7"),
            &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            }
        )
        .unwrap_err(),
        BufferedModelError::Acquisition {
            source: BufferedSourceError::Acquisition(
                precision_wire_model::BufferedAcquisitionError::UnacquiredNode
            )
        }
    ));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let error = document
        .with_model::<MarkerOnly, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(
        matches!(error, ModelSourceError::Source { source: SourceError::Acquisition { source: BufferedSourceError::Acquisition(precision_wire_model::BufferedAcquisitionError::UnsupportedModel { target }) } } if target == std::any::type_name::<MarkerOnly>())
    );
    assert_eq!(effects, 0);
    assert_eq!(
        document
            .with_model::<Buffered<u16>, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
}

#[test]
fn ordinary_buffered128_is_unavailable_while_strict_decimal_text_remains_supported() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"1", &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<Buffered<i128>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: BufferedModelError::Domain {
                source: BufferedOperationError::UnsupportedInteger { target: "i128" }
            }
        }
    ));
    let error = document
        .with_model::<Buffered<u128>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: BufferedModelError::Domain {
                source: BufferedOperationError::UnsupportedInteger { target: "u128" }
            }
        }
    ));
    assert_eq!(effects, 0);
    source_parity::parity_as::<Buffered<DecimalText<i128>>, String>(
        br#""170141183460469231731687303715884105727""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity_as::<Buffered<DecimalText<u128>>, String>(
        br#""340282366920938463463374607431768211455""#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[derive(Debug)]
struct Alternative;
impl BufferedSourceModel for Alternative {
    type Error = ModelProjectionError<precision_wire_model::ScalarSourceError>;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(
            <u16 as BufferedSourceModel>::visit_buffered_failure_diagnostics,
            visitor,
        )
    }
    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        assert!(matches!(
            project_buffered_model_source::<i128>(operation.context(), source, &mut |_| panic!(
                "unsupported candidate has no effects"
            )),
            Err(ModelProjectionError::Domain {
                source: BufferedOperationError::UnsupportedInteger { target: "i128" }
            })
        ));
        project_buffered_model_source::<u16>(operation.context(), source, visitor)
    }
}

#[test]
fn failed_buffered_candidate_stop_unwind_and_fresh_acquired_reuse_remain_distinct() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .with_model::<Buffered<Alternative>, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(effects, 1);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<Buffered<Alternative>, Infallible>(&mut |_| {
            panic!("typed buffered callback unwind")
        });
    }));
    assert!(caught.is_err());
    assert_eq!(
        document
            .with_model::<Buffered<Alternative>, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 2);
    assert_eq!(memory.retained_bytes(), 0);
}

use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = BufferedDeclarationView)]
#[wire_source(error = DirectDeclarationError, buffered_error = BufferedDeclarationError)]
struct BufferedDeclaration {
    required: u8,
    #[serde(default)]
    enabled: bool,
    optional: Option<u16>,
    #[serde(skip)]
    ignored: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entries: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = WrappedView)]
#[wire_source(error = DirectWrappedError, buffered_error = BufferedWrappedError)]
struct Wrapped(Option<u16>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = TransparentView)]
#[wire_source(error = DirectTransparentError, buffered_error = BufferedTransparentError)]
struct Transparent(Option<u16>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = RequiredWrapperView)]
#[wire_source(error = DirectRequiredWrapperError, buffered_error = BufferedRequiredWrapperError)]
struct RequiredWrapper {
    wrapped: Wrapped,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OptionalWrapperView)]
#[wire_source(error = DirectOptionalWrapperError, buffered_error = BufferedOptionalWrapperError)]
struct OptionalWrapper {
    wrapped: Transparent,
}

#[test]
fn one_declaration_preserves_buffered_defaults_skips_missing_and_newtype_semantics() {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    assert_eq!(
        serde_json::from_slice::<BufferedDeclaration>(br#"{"required":1}"#)
            .unwrap()
            .ignored,
        0
    );
    for bytes in [
        br#"{"required":1}"#.as_slice(),
        br#"{"required":2,"optional":65535,"entries":[1,2]}"#,
        br"[1,false,null,[]]",
    ] {
        source_parity::parity_as::<Buffered<BufferedDeclaration>, BufferedDeclaration>(
            bytes, &modes,
        );
    }
    for bytes in [br#"{"wrapped":null}"#.as_slice(), br#"{"wrapped":7}"#] {
        source_parity::parity_as::<Buffered<RequiredWrapper>, RequiredWrapper>(bytes, &modes);
        source_parity::parity_as::<Buffered<OptionalWrapper>, OptionalWrapper>(bytes, &modes);
    }
    source_parity::parity_as::<Buffered<OptionalWrapper>, OptionalWrapper>(b"{}", &modes);
    assert!(serde_json::from_slice::<RequiredWrapper>(b"{}").is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"{}", &memory).unwrap();
    let error = document
        .with_model::<Buffered<RequiredWrapper>, Infallible>(&mut |_| {
            panic!("required ordinary newtype has no consumer effect")
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: BufferedModelError::Domain {
                source: precision_wire_model::ObjectModelError::Declaration {
                    source: BufferedRequiredWrapperError::Missing { field: "wrapped" }
                }
            }
        }
    ));
    for bytes in [br#"{"required":1,"ignored":2}"#.as_slice(), b"[1]"] {
        assert!(serde_json::from_slice::<BufferedDeclaration>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        assert!(
            document
                .with_model::<Buffered<BufferedDeclaration>, Infallible>(&mut |_| panic!(
                    "invalid buffered declaration has no consumer effect"
                ))
                .is_err()
        );
    }
}

#[derive(Debug)]
struct Repeated;
impl BufferedSourceModel for Repeated {
    type Error = Infallible;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match *source {}
    }
    fn with_buffered_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let _ = visitor(&1_u8);
        let _ = visitor(&2_u8);
        Ok(Projection::Completed)
    }
}

#[test]
fn first_typed_caller_cause_survives_later_buffered_model_violation() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"7", &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<Buffered<Repeated>, std::io::Error>(&mut |_| {
            effects += 1;
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ModelSourceError::Visitor { source } = error else {
        panic!("first typed visitor cause: {error:?}")
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
    assert_eq!(effects, 1);
    assert_eq!(
        document
            .with_model::<Buffered<u16>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}
