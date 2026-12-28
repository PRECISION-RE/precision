//! Each text of an answer declared the product's that no pattern or closed list of the contract fixes, with the
//! reason the product alone writes it.
//!
//! `cargo run -p xtask -- product-texts` lists them from the sources.
//! A field that joins the list fails this test until its reason is written here, and a reason has to be true: a
//! text an outside party writes is a record, whoever carries it.

use std::collections::BTreeMap;

use precision_contract_projection::{DescriptorModel, GuardrailChecker};

use Reason::{Attested, Constant, Decoder, Identifier, RunningProducer, Time, Token};

/// Why the product alone writes a text.
#[derive(Debug, Clone, Copy)]
enum Reason {
    /// Written from a typed identifier or digest, or a git object name.
    Identifier,
    /// A continuation the product encodes from a digest and the key of its listing.
    Token,
    /// One of the constant texts of the code.
    Constant,
    /// The decoder's writing of an instruction, from numbers and its own vocabulary, with no symbol.
    Decoder,
    /// The producer that runs, never read from the project tree.
    RunningProducer,
    /// The attested implementation of the running program, never read from the project tree.
    Attested,
    /// The writing of a time the program read.
    Time,
}

/// The texts and their reasons.
const REASONS: &[(&str, Reason)] = &[
    ("precision.abi.v1.ConventionSupport.claims", Identifier),
    ("precision.analysis.v1.InstructionLine.text", Decoder),
    (
        "precision.analysis.v1.StaticReportCitation.producer",
        RunningProducer,
    ),
    (
        "precision.analysis.v1.StaticReportCitation.producer_version",
        RunningProducer,
    ),
    ("precision.pagination.v1.PageRefusal.item_id", Identifier),
    ("precision.pagination.v1.PageRefusal.bound", Constant),
    ("precision.analysis.v1.LoadInputResponse.input", Identifier),
    (
        "precision.analysis.v1.LoadConfigurationValue.field",
        Constant,
    ),
    ("precision.analysis.v1.TokenLegend.token_types", Constant),
    (
        "precision.analysis.v1.TokenLegend.token_modifiers",
        Constant,
    ),
    (
        "precision.analysis.v1.DisassembleLinearResponse.next_page_token",
        Token,
    ),
    ("precision.analysis.v1.DecodedInstruction.mnemonic", Decoder),
    (
        "precision.analysis.v1.CompareDecodersResponse.primary_decoder",
        RunningProducer,
    ),
    (
        "precision.analysis.v1.CompareDecodersResponse.secondary_decoder",
        RunningProducer,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse.producer",
        RunningProducer,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse.producer_version",
        RunningProducer,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse.input",
        Identifier,
    ),
    (
        "precision.analysis.v1.AnalyzeStaticResponse.decoder",
        RunningProducer,
    ),
    ("precision.analysis.v1.StaticMsvcNameValue.label", Constant),
    ("precision.types.v1.DataTypeSupport.claims", Identifier),
    ("precision.types.v1.PrototypeSupport.claims", Identifier),
    ("precision.annotation.v1.ChangeReceipt.claim_id", Identifier),
    ("precision.annotation.v1.ClaimImageAnchor.input", Identifier),
    ("precision.annotation.v1.ClaimRecord.id", Identifier),
    ("precision.annotation.v1.ClaimDecision.conflict", Identifier),
    (
        "precision.annotation.v1.ClaimDecision.predecessors",
        Identifier,
    ),
    (
        "precision.annotation.v1.ExaminedNamespace.evidence_address",
        Identifier,
    ),
    (
        "precision.annotation.v1.NamespaceEvidence.evidence_address",
        Identifier,
    ),
    (
        "precision.annotation.v1.AssertionSupport.claims",
        Identifier,
    ),
    ("precision.annotation.v1.StorageSupport.claims", Identifier),
    (
        "precision.annotation.v1.MembershipSupport.claims",
        Identifier,
    ),
    (
        "precision.annotation.v1.TargetSetResolution.closed_by",
        Identifier,
    ),
    (
        "precision.annotation.v1.ReferenceSetResolution.closed_by",
        Identifier,
    ),
    (
        "precision.annotation.v1.ClaimDisposition.claim_id",
        Identifier,
    ),
    ("precision.annotation.v1.NameSupport.claims", Identifier),
    ("precision.annotation.v1.CommentEntry.claim_id", Identifier),
    ("precision.annotation.v1.ChosenClaims.claims", Identifier),
    ("precision.annotation.v1.BoundarySupport.claims", Identifier),
    ("precision.annotation.v1.Conflict.id", Identifier),
    ("precision.annotation.v1.Conflict.claims", Identifier),
    (
        "precision.annotation.v1.ConflictEvidence.revision",
        Identifier,
    ),
    ("precision.annotation.v1.ConflictDetails.id", Identifier),
    (
        "precision.annotation.v1.GetExaminedEvidenceResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.NativeProviderDescriptor.name",
        Attested,
    ),
    (
        "precision.analysis.v1.NativeProviderDescriptor.version",
        Attested,
    ),
    (
        "precision.analysis.v1.NativeProviderDescriptor.artifact",
        Attested,
    ),
    (
        "precision.analysis.v1.NativeProviderDescriptor.declared_semantics",
        Attested,
    ),
    ("precision.analysis.v1.NativeResourceLimit.name", Constant),
    ("precision.analysis.v1.NativeRecipe.artifact", Attested),
    (
        "precision.analysis.v1.NativeRetentionBound.remedy",
        Constant,
    ),
    (
        "precision.analysis.v1.NativeBaselineUnavailable.confirming_operation",
        Constant,
    ),
    (
        "precision.analysis.v1.NativeDrift.confirming_operation",
        Constant,
    ),
    (
        "precision.analysis.v1.ListNativeNamespaceEvidenceResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.ListNativeNamespacesResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.ListNativeNamespaceClaimsResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.ListNativeClaimOwnersResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.ListNativeInvocationsResponse.next_page_token",
        Token,
    ),
    (
        "precision.analysis.v1.NativeUnverifiedNamespace.operation",
        Constant,
    ),
    (
        "precision.analysis.v1.NativeUnverifiedNamespace.bound",
        Constant,
    ),
    (
        "precision.analysis.v1.NativeUnverifiedNamespace.figure_kind",
        Constant,
    ),
    (
        "precision.analysis.v1.NativeUnverifiedNamespace.remedy",
        Constant,
    ),
    (
        "precision.analysis.v1.ListNativeSelectionsResponse.next_page_token",
        Token,
    ),
    ("precision.operation.v1.RefusalRemedy.remedy", Constant),
    ("precision.operation.v1.Task.task_id", Identifier),
    ("precision.operation.v1.Task.created_at", Time),
    ("precision.operation.v1.Task.last_updated_at", Time),
    (
        "precision.operation.v1.ListTasksResponse.next_cursor",
        Identifier,
    ),
    (
        "precision.project.v1.CheckpointResponse.revision",
        Identifier,
    ),
    (
        "precision.project.v1.GetStatusResponse.branch_tip",
        Identifier,
    ),
    ("precision.project.v1.GetStatusResponse.inputs", Identifier),
    (
        "precision.query.v1.SearchStringsResponse.next_page_token",
        Token,
    ),
    ("precision.query.v1.RelationSupport.claim_ids", Identifier),
    (
        "precision.query.v1.RelationSupport.excluding_claim_ids",
        Identifier,
    ),
    (
        "precision.query.v1.ReferencesResponse.next_page_token",
        Token,
    ),
    (
        "precision.query.v1.ContainingFunction.claim_ids",
        Identifier,
    ),
    ("precision.query.v1.FunctionName.claim_ids", Identifier),
    ("precision.query.v1.FunctionReturn.claim_ids", Identifier),
    ("precision.query.v1.Function.coverage_claim_ids", Identifier),
    (
        "precision.query.v1.ListFunctionsResponse.next_page_token",
        Token,
    ),
    ("precision.query.v1.CodeComment.claim_id", Identifier),
    ("precision.query.v1.CodeResponse.next_page_token", Token),
    ("precision.store.v1.StoreLayoutRefusal.kind", Constant),
    ("precision.store.v1.StoreLayoutRefusal.remedy", Constant),
];

#[test]
fn every_product_text_no_rule_fixes_has_its_reason() {
    let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
    let listed = GuardrailChecker::open_product_texts(&model).unwrap();
    let reasons: BTreeMap<&str, Reason> = REASONS.iter().copied().collect();
    assert_eq!(reasons.len(), REASONS.len(), "a text has one reason");

    let unexplained: Vec<&String> = listed
        .iter()
        .filter(|text| !reasons.contains_key(text.as_str()))
        .collect();
    let gone: Vec<&str> = reasons
        .keys()
        .copied()
        .filter(|text| !listed.iter().any(|found| found == text))
        .collect();

    assert!(
        unexplained.is_empty(),
        "no reason is written for {unexplained:#?}"
    );
    assert!(
        gone.is_empty(),
        "a reason stays for a text the contract no longer has: {gone:#?}"
    );
}
