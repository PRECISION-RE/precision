use crate::support::{
    Harness,
    evidence::{import_evidence, namespace_evidence, stored_evidence},
    human,
};
use connectrpc::CodecFormat;
use precision_contract::precision::annotation::v1 as wire;

#[tokio::test]
async fn evidence_pages_resume_inside_a_chunk_and_cross_chunks_with_changed_budgets() {
    let harness = Harness::new();
    let (address, expected) = stored_evidence(
        &harness.directory,
        harness.api.operations().project().journal(),
    );
    let who = human("evidence-page", "reader");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = wire::AnnotationServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let first = client
            .get_examined_evidence(wire::GetExaminedEvidenceRequest {
                evidence_address: address.clone(),
                page_size: 3,
                max_page_bytes: Some(2000),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.namespaces.len(), 3);
        assert_eq!(first.refusals, []);
        let mut records: Vec<_> = first
            .namespaces
            .into_iter()
            .map(|record| record.namespace_id)
            .collect();
        let mut token = first.next_page_token;
        while let Some(cursor) = token {
            let page = client
                .get_examined_evidence(wire::GetExaminedEvidenceRequest {
                    evidence_address: address.clone(),
                    page_token: Some(cursor),
                    page_size: 7,
                    max_page_bytes: Some(3000),
                    ..Default::default()
                })
                .await
                .unwrap()
                .into_owned();
            assert!(page.namespaces.len() <= 7);
            assert_eq!(page.refusals, []);
            records.extend(
                page.namespaces
                    .into_iter()
                    .map(|record| record.namespace_id),
            );
            token = page.next_page_token;
            assert!(records.len() <= expected.len());
        }
        assert_eq!(records, expected);
    }
}

const WITNESSES: usize = 12_289;

fn evidence_with_large_middle_record() -> [precision_claims::NamespaceEvidence; 3] {
    use precision_binary_model::InputIdentity;
    use precision_claims::{ReadCertificate, ReadObservation, ReadSelector};
    use precision_resource_bounds::{ResourceBound, ResourceBounds};

    let mut records = [
        namespace_evidence(0),
        namespace_evidence(1),
        namespace_evidence(2),
    ];
    records[1].reads = ReadCertificate::new(
        (0..WITNESSES)
            .map(|index| {
                ReadObservation::builder()
                    .selector(ReadSelector::Policy)
                    .witness(InputIdentity::of_content(&index.to_le_bytes()))
                    .build()
            })
            .collect(),
    );
    let inline = precision_project_format::encode_record(&records[1]).unwrap();
    assert!(
        u64::try_from(inline.len()).unwrap()
            > ResourceBounds::default().limit(ResourceBound::ProjectRecordSize)
    );
    records
}

#[tokio::test]
async fn split_evidence_has_one_cursor_and_one_typed_refusal_across_changed_page_offers() {
    use precision_resource_bounds::ResourceBound;

    const SMALL_OFFER: u64 = 2_000;
    let harness = Harness::new();
    let records = evidence_with_large_middle_record();
    let address = import_evidence(
        &harness.directory,
        harness.api.operations().project().journal(),
        &records,
    );
    let request = |page_token, page_size, max_page_bytes| wire::GetExaminedEvidenceRequest {
        evidence_address: address.clone(),
        page_token,
        page_size,
        max_page_bytes,
        ..Default::default()
    };
    let who = human("evidence-page", "reader");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = wire::AnnotationServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let first = client
            .get_examined_evidence(request(None, 1, Some(SMALL_OFFER)))
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.refusals, []);
        assert_eq!(first.namespaces.len(), 1);
        assert_eq!(
            first.namespaces[0].namespace_id,
            records[0].namespace.identity().to_string()
        );
        let cursor = first.next_page_token.unwrap();

        let limited = client
            .get_examined_evidence(request(Some(cursor.clone()), 1, Some(SMALL_OFFER)))
            .await
            .unwrap()
            .into_owned();
        assert_eq!(limited.namespaces, []);
        assert_eq!(limited.refusals.len(), 1);
        let refusal = &limited.refusals[0];
        assert_eq!(refusal.item_id, "0:1");
        assert_eq!(refusal.bound, ResourceBound::ApiResponseSize.name());
        assert_eq!(refusal.limit, SMALL_OFFER);
        assert!(refusal.attempted > SMALL_OFFER);

        let complete = client
            .get_examined_evidence(request(Some(cursor), 1, None))
            .await
            .unwrap()
            .into_owned();
        assert_eq!(complete.refusals, []);
        assert_eq!(complete.namespaces.len(), 1);
        let middle = &complete.namespaces[0];
        assert_eq!(
            middle.namespace_id,
            records[1].namespace.identity().to_string()
        );
        assert_eq!(middle.evidence_address, address);
        assert_eq!(middle.reads.len(), WITNESSES);
        for (read, expected) in middle.reads.iter().zip(records[1].reads.observations()) {
            assert_eq!(read.witness, expected.witness().to_string());
        }
        let after = limited.next_page_token.unwrap();
        assert_eq!(complete.next_page_token.as_ref(), Some(&after));
        let tail = client
            .get_examined_evidence(request(Some(after), 2, Some(SMALL_OFFER)))
            .await
            .unwrap()
            .into_owned();
        assert_eq!(tail.refusals, []);
        assert_eq!(tail.namespaces.len(), 1);
        assert_eq!(
            tail.namespaces[0].namespace_id,
            records[2].namespace.identity().to_string()
        );
        assert!(tail.next_page_token.is_none());
    }
}

#[tokio::test]
async fn examined_evidence_charges_projected_reads_while_the_source_window_is_retained() {
    use precision_operations::OperationsConfig;
    use precision_resource_bounds::ResourceBounds;

    // The chunk and its source window fit. The generated observations and selectors must also fit.
    const MEMORY: u64 = 3 * 1024 * 1024;
    let harness = Harness::new();
    let records = evidence_with_large_middle_record();
    let address = import_evidence(
        &harness.directory,
        harness.api.operations().project().journal(),
        &records,
    );
    let harness = harness.reopened_with_config(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_memory_bytes(MEMORY).build())
            .build(),
    );
    let who = human("evidence-page", "reader");
    let operations = harness.api.operations();
    let source = operations
        .namespace_evidence_window_with(
            precision_claims::EvidenceAddress::new(address.parse().unwrap()),
            Some(precision_journal::EvidencePosition::default()),
            1,
            |rows, _| Ok::<_, std::convert::Infallible>(std::ops::ControlFlow::Continue(rows)),
        )
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(source.len(), 1);
    assert_eq!(source[0].1, records[1]);
    drop(source);
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = wire::AnnotationServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let mut request = wire::GetExaminedEvidenceRequest {
            evidence_address: address.clone(),
            page_size: 1,
            ..Default::default()
        };
        let first = client
            .get_examined_evidence(request.clone())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.namespaces.len(), 1);
        request.page_token = Some(first.next_page_token.unwrap());
        let error = client.get_examined_evidence(request).await.unwrap_err();
        assert_eq!(error.code, connectrpc::ErrorCode::ResourceExhausted);
    }
}
