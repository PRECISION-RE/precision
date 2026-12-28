//! The fields of the embedded contract that carry text the product did not write, found through every operation.
//!
//! The expected origins come from the requirement: the fields reviews listed as carrying the text of the analysed
//! program, the names and comments users and agents write, and the messages composed around them.

use std::collections::BTreeMap;

use precision_contract_projection::TextOrigin::{Mixed, Program, Record};
use precision_contract_projection::{
    DescriptorModel, SchemaProjector, TEXT_ORIGIN_KEYWORD, TextOrigin,
};
use precision_registry::OperationRegistry;
use serde_json::Value;

/// Field, as `message.field`, that an operation answers with and the origin it must declare.
const REQUIRED: &[(&str, TextOrigin)] = &[
    (
        "precision.analysis.v1.CompareDecodersResponse/precision.analysis.v1.Disagreement.instructionBytes",
        Program,
    ),
    (
        "precision.analysis.v1.ListSectionsResponse/precision.analysis.v1.Section.name",
        Program,
    ),
    (
        "precision.analysis.v1.ListImportsResponse/precision.analysis.v1.ImportedModule.name",
        Program,
    ),
    (
        "precision.analysis.v1.ListImportsResponse/precision.analysis.v1.ImportedSymbol.name",
        Program,
    ),
    (
        "precision.analysis.v1.ListExportsResponse/precision.analysis.v1.ExportTable.moduleName",
        Program,
    ),
    (
        "precision.analysis.v1.ListExportsResponse/precision.analysis.v1.ExportedSymbol.name",
        Program,
    ),
    (
        "precision.analysis.v1.ListExportsResponse/precision.analysis.v1.ExportedSymbol.forwarder",
        Program,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse/precision.analysis.v1.StaticStringCandidate.text",
        Program,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse/precision.analysis.v1.StaticRttiClass.decoratedName",
        Program,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse/precision.analysis.v1.StaticRttiBase.decoratedName",
        Program,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse/precision.analysis.v1.StaticExceptionCatch.decoratedName",
        Program,
    ),
    (
        "precision.query.v1.SearchStringsResponse/precision.query.v1.StringMatch.text",
        Program,
    ),
    (
        "precision.query.v1.ListFunctionsResponse/precision.query.v1.Function.import",
        Program,
    ),
    (
        "precision.query.v1.ListFunctionsResponse/precision.query.v1.FunctionName.name",
        Record,
    ),
    (
        "precision.query.v1.CodeResponse/precision.query.v1.CodeString.text",
        Program,
    ),
    (
        "precision.query.v1.CodeResponse/precision.query.v1.CodeReference.import",
        Program,
    ),
    (
        "precision.query.v1.CodeResponse/precision.query.v1.CodeComment.text",
        Record,
    ),
    (
        "precision.query.v1.CodeResponse/precision.query.v1.FunctionName.name",
        Record,
    ),
    (
        "precision.query.v1.CodeResponse/precision.analysis.v1.InstructionLine.bytes",
        Program,
    ),
    (
        "precision.annotation.v1.GetAnnotationsResponse/precision.annotation.v1.NameSupport.name",
        Record,
    ),
    (
        "precision.annotation.v1.GetAnnotationsResponse/precision.annotation.v1.CommentEntry.text",
        Record,
    ),
    (
        "precision.annotation.v1.GetClaimsResponse/precision.annotation.v1.NameAssertion.name",
        Record,
    ),
    (
        "precision.annotation.v1.GetClaimsResponse/precision.annotation.v1.ClaimValue.comment",
        Record,
    ),
    (
        "precision.operation.v1.GetTaskResponse/precision.operation.v1.Task.resultJson",
        Mixed,
    ),
    (
        "precision.operation.v1.GetTaskResponse/precision.operation.v1.Task.statusMessage",
        Mixed,
    ),
    // A producer's name and version are whatever a request or a project tree wrote.
    (
        "precision.annotation.v1.GetClaimsResponse/precision.annotation.v1.ClaimRecord.producer",
        Record,
    ),
    (
        "precision.annotation.v1.GetClaimsResponse/precision.annotation.v1.ClaimRecord.producerVersion",
        Record,
    ),
    (
        "precision.annotation.v1.GetArbitrationPolicyResponse/precision.annotation.v1.SourceSelector.producer",
        Record,
    ),
    (
        "precision.annotation.v1.GetArbitrationPolicyResponse/precision.annotation.v1.SourceSelector.version",
        Record,
    ),
    (
        "precision.analysis.v1.ListNativeSelectionsResponse/precision.analysis.v1.NativeProducerIdentity.name",
        Record,
    ),
    (
        "precision.analysis.v1.ListNativeSelectionsResponse/precision.analysis.v1.NativeProducerIdentity.version",
        Record,
    ),
    // The integer a user or a producer asserts.
    (
        "precision.annotation.v1.GetClaimsResponse/precision.types.v1.IntegerValue.signedBytesBe",
        Record,
    ),
];

/// Every marked field reachable from the answer of each operation, as `answer/message.field`.
fn marked_fields() -> BTreeMap<String, TextOrigin> {
    let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
    let projector = SchemaProjector::new(&model);
    let mut found = BTreeMap::new();
    for operation in OperationRegistry::embedded().unwrap().operations() {
        let schema = projector.message_schema(operation.response()).unwrap();
        let root = std::iter::once((operation.response().to_owned(), &schema));
        let definitions = schema["$defs"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, definition)| (name.clone(), definition));
        for (message, definition) in root.chain(definitions) {
            for (field, node) in definition["properties"].as_object().into_iter().flatten() {
                let values = node.get("items").unwrap_or(node);
                if let Some(origin) = values.get(TEXT_ORIGIN_KEYWORD).and_then(Value::as_str) {
                    found.insert(
                        format!("{}/{message}.{field}", operation.response()),
                        TextOrigin::from_name(origin).unwrap(),
                    );
                }
            }
        }
    }
    found
}

#[test]
fn every_field_that_carries_text_the_product_did_not_write_says_so() {
    let found = marked_fields();

    for (field, origin) in REQUIRED {
        assert_eq!(found.get(*field), Some(origin), "{field}");
    }
}
