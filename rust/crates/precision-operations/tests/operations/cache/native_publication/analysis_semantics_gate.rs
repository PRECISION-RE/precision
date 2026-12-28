//! Complete finite native output oracle consumed by the xtask semantics gate.

use super::super::support::{artifact, native_images, open};
use crate::support::{Workspace, human};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceEvidence;
use precision_fixtures::{
    NATIVE_SEMANTICS_RECEIPT_PREFIX, NativeSemanticsFixture, NativeSemanticsReceipt,
};
use precision_operations::{ANALYSIS_SEMANTICS_VERSION, AnalysisParts};
use precision_resource_bounds::ResourceBounds;
use std::sync::Arc;

fn composition() -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(
            precision_loader_object::ObjectLoader::attested_declaring(
                artifact(),
                Some(ANALYSIS_SEMANTICS_VERSION),
            )
            .unwrap(),
        ))
        .primary_decoder(Arc::new(
            precision_decoder_iced_x86::IcedDecoder::attested_declaring(
                artifact(),
                Some(ANALYSIS_SEMANTICS_VERSION),
            )
            .unwrap(),
        ))
        .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
        .msvc_metadata(Arc::new(
            precision_msvc_pelite::PeliteMsvcMetadata::attested_declaring(
                artifact(),
                Some(ANALYSIS_SEMANTICS_VERSION),
            )
            .unwrap(),
        ))
        .native_analysis_artifact(artifact())
        .build()
}

fn native_output() -> NativeSemanticsReceipt {
    let mut digests = Vec::new();
    let mut fixtures = Vec::new();
    for bytes in native_images() {
        let workspace = Workspace::new();
        let operations = open(&workspace, composition(), ResourceBounds::default());
        let path = workspace.root().join("native-semantics.exe");
        std::fs::write(&path, bytes).unwrap();
        let input = operations
            .load_input(&path, &human("native-semantics", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete")
            .image()
            .identity();
        let produced = operations
            .produce_native(input, &[], 3)
            .unwrap()
            .continue_value()
            .expect("native production must complete");
        let report = InputIdentity::of_content(
            &precision_project_format::encode_identity(produced.analysis.report()).unwrap(),
        );
        let catalog = crate::support::complete_status(&operations)
            .unwrap()
            .catalog;
        let namespace = produced.namespace;
        let qualification = catalog.qualification(namespace).unwrap().unwrap();
        let reads = catalog.reads(namespace).unwrap().unwrap();
        let content = catalog.content_digest(namespace).unwrap();
        let evidence = NamespaceEvidence {
            namespace,
            reads: reads.clone(),
            qualification: qualification.clone(),
        };
        digests.push((
            input,
            report,
            content,
            precision_project_format::namespace_evidence_digest(&evidence).unwrap(),
        ));
        fixtures.push(
            NativeSemanticsFixture::builder()
                .input(input)
                .report(report)
                .claims(catalog.claims(namespace).unwrap().unwrap().len())
                .reads(reads.observations().len())
                .references(qualification.references.len())
                .return_reads(qualification.return_reads.len())
                .return_queries(qualification.return_queries.len())
                .refusals(qualification.refusals.len())
                .build(),
        );
    }
    assert!(fixtures.iter().any(|fixture| fixture.references > 0));
    assert!(fixtures.iter().any(|fixture| fixture.return_queries > 0));
    assert!(fixtures.iter().any(|fixture| fixture.refusals > 0));
    NativeSemanticsReceipt::builder()
        .version(ANALYSIS_SEMANTICS_VERSION.parse().unwrap())
        .digest(InputIdentity::of_content(
            &precision_project_format::encode_identity(&digests).unwrap(),
        ))
        .fixtures(fixtures)
        .build()
}

#[test]
#[ignore = "executed by xtask analysis-semantics and analysis-semantics-baseline"]
fn emits_complete_native_semantics_receipt() {
    let receipt = native_output();
    assert_eq!(
        receipt,
        native_output(),
        "complete fixture receipts must repeat exactly"
    );
    println!(
        "\n{NATIVE_SEMANTICS_RECEIPT_PREFIX}{}",
        serde_json::to_string(&receipt).unwrap()
    );
}
