//! Declared Option omission follows semantic presence after normalization.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_project_format::EmissionMode;
use precision_wire_model::{
    Buffered, BufferedSource, BufferedSourceModel, FieldOmission, ModelVisitor, NodeVisitor,
    Projection, SourceModel, SourceNode, WireNode, WireValue, omits_field,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::ControlFlow;
#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug)]
struct NormalizedNull;
impl<'de> Deserialize<'de> for NormalizedNull {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        u8::deserialize(deserializer).map(|_| Self)
    }
}
impl Serialize for NormalizedNull {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}
impl WireValue for NormalizedNull {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Null)
    }
}
impl SourceModel for NormalizedNull {
    type Error = precision_wire_model::ScalarSourceError;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <u8 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }
    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        u8::with_source(operation, source, &mut |_| visitor(&Self))
    }
}
impl BufferedSourceModel for NormalizedNull {
    type Error = <u8 as BufferedSourceModel>::Error;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <u8 as BufferedSourceModel>::visit_buffered_failure_diagnostics(source, visitor)
    }
    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        u8::with_buffered_source(operation, source, &mut |_| visitor(&Self))
    }
}
#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view=SemanticOptionView)]
#[wire_source(error=SemanticOptionError,buffered_error=BufferedSemanticOptionError)]
struct SemanticOption {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<NormalizedNull>,
}

#[test]
fn nested_owned_option_omission_matches_the_original_presence_predicate() {
    let value = Some(None::<u8>);
    assert!(value.is_some());
    assert_eq!(
        omits_field(&value, FieldOmission::AbsentOption).unwrap(),
        value.is_none()
    );
    assert!(omits_field(&None::<u8>, FieldOmission::AbsentOption).unwrap());
    assert!(!omits_field(&Some(1_u8), FieldOmission::AbsentOption).unwrap());
}

fn normalized_option_parity<S: SourceModel>() {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    let owned: SemanticOption = serde_json::from_slice(br#"{"value":1}"#).unwrap();
    assert!(owned.value.is_some());
    assert_eq!(
        precision_project_format::encode_record(&owned).unwrap(),
        br#"{"value":null}"#
    );
    for bytes in [
        br#"{"value":1}"#.as_slice(),
        b"[1]",
        b"{}",
        br#"{"value":null}"#,
        b"[null]",
    ] {
        source_parity::parity_as::<S, SemanticOption>(bytes, &modes);
    }
}
#[test]
fn generated_direct_some_null_normalization_keeps_the_field() {
    source_parity::parity::<SemanticOption>(b"{}", &[EmissionMode::Record, EmissionMode::Identity]);
    normalized_option_parity::<SemanticOption>();
}
#[test]
fn generated_buffered_some_null_normalization_keeps_the_field() {
    normalized_option_parity::<Buffered<SemanticOption>>();
}
