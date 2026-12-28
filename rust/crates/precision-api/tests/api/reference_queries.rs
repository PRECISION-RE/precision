//! References to and from an address and the containing function, through the generated Connect services.

use connectrpc::ErrorCode;
use precision_contract::precision::annotation::v1::{CrossReferenceKind, ReferenceMembership};
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::query::v1::{
    AddressPlacement, ContainingFunctionRequest, QueriedAddress, Reference, ReferenceKind,
    ReferencesRequest, ReferencesResponse, RowSupport,
};
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image_with_code};

use crate::support::code_of;
use crate::support::queries::{Analysed, cross_reference, queried, runtime};
use crate::support::query_images::{
    CALLEE, DIRECT_CALL, IMMEDIATE_PUSH, OUTSIDE, SLOT, SLOT_CALL, reference_code,
};

/// An address the section holds in memory beyond the bytes of the file.
const ZERO_FILLED: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x800;

/// Offset in the file of the virtual size field of the only section header.
const SECTION_VIRTUAL_SIZE_OFFSET: usize = 0x180;
/// Virtual size that leaves the end of the section without file bytes.
const SECTION_VIRTUAL_SIZE: u32 = 0x1000;

/// The reference image with a section whose end holds no file byte.
fn image() -> Vec<u8> {
    let mut bytes = small_image_with_code(&reference_code());
    bytes[SECTION_VIRTUAL_SIZE_OFFSET..SECTION_VIRTUAL_SIZE_OFFSET + 4]
        .copy_from_slice(&SECTION_VIRTUAL_SIZE.to_le_bytes());
    bytes
}

async fn prepared() -> Analysed {
    Analysed::new(&image()).await
}

fn request(analysed: &Analysed, address: &StagedAddress) -> ReferencesRequest {
    ReferencesRequest {
        input: analysed.input.clone(),
        address: queried(address).into(),
        ..Default::default()
    }
}

async fn to(analysed: &Analysed, request: ReferencesRequest) -> ReferencesResponse {
    analysed
        .queries()
        .references_to(request)
        .await
        .unwrap()
        .into_owned()
}

async fn from(analysed: &Analysed, request: ReferencesRequest) -> ReferencesResponse {
    analysed
        .queries()
        .references_from(request)
        .await
        .unwrap()
        .into_owned()
}

/// The support, stating claims and excluding claims of each relation of one row.
type Relations = Vec<(CrossReferenceKind, RowSupport, Vec<String>, Vec<String>)>;

fn relations(row: &Reference) -> Relations {
    row.relations
        .iter()
        .map(|found| {
            (
                found.relation.as_known().unwrap(),
                found.support.as_known().unwrap(),
                found.claim_ids.clone(),
                found.excluding_claim_ids.clone(),
            )
        })
        .collect()
}

/// The relation of a row that the report alone records.
fn recorded(
    relation: CrossReferenceKind,
) -> (CrossReferenceKind, RowSupport, Vec<String>, Vec<String>) {
    (
        relation,
        RowSupport::ROW_SUPPORT_REPORT_CANDIDATE,
        Vec::new(),
        Vec::new(),
    )
}

/// Source, destination, kind, relations and holding functions of one row.
type Row = (u64, Option<u64>, ReferenceKind, Relations, Vec<u64>);

fn rows(references: &[Reference]) -> Vec<Row> {
    references
        .iter()
        .map(|row| {
            (
                row.source.as_option().unwrap().address,
                row.destination.as_option().map(|found| found.address),
                row.kind.as_known().unwrap(),
                relations(row),
                row.containing_functions.clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn references_to_a_slot_hold_one_row_per_instruction() {
    let analysed = prepared().await;

    let response = to(&analysed, request(&analysed, &runtime(SLOT))).await;

    assert_eq!(
        response.placement.as_known(),
        Some(AddressPlacement::ADDRESS_PLACEMENT_FILE_BACKED)
    );
    assert_eq!(
        rows(&response.references),
        [
            (
                SLOT_CALL,
                Some(SLOT),
                ReferenceKind::REFERENCE_KIND_CALL_THROUGH_SLOT,
                vec![
                    recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_CALL),
                    recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_DATA),
                ],
                vec![SMALL_IMAGE_TEXT_ADDRESS],
            ),
            (
                IMMEDIATE_PUSH,
                Some(SLOT),
                ReferenceKind::REFERENCE_KIND_DATA_IMMEDIATE,
                vec![recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_DATA)],
                vec![SMALL_IMAGE_TEXT_ADDRESS],
            ),
        ]
    );
}

#[tokio::test]
async fn references_from_an_instruction_name_their_destination_without_the_fall_through() {
    let analysed = prepared().await;

    let response = from(&analysed, request(&analysed, &runtime(DIRECT_CALL))).await;

    assert_eq!(
        rows(&response.references),
        [(
            DIRECT_CALL,
            Some(CALLEE),
            ReferenceKind::REFERENCE_KIND_CALL,
            vec![recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_CALL)],
            vec![SMALL_IMAGE_TEXT_ADDRESS],
        )]
    );
}

#[tokio::test]
async fn a_file_offset_is_converted_and_the_rows_state_the_runtime_stage() {
    let analysed = prepared().await;
    let offset = StagedAddress {
        stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
        address: precision_fixtures::SMALL_IMAGE_CODE_FILE_OFFSET as u64 + 0x20,
        ..Default::default()
    };

    let response = to(&analysed, request(&analysed, &offset)).await;

    assert_eq!(response.address.as_option(), Some(&runtime(CALLEE)));
    assert_eq!(response.references.len(), 1);
    assert_eq!(
        response.references[0].source.as_option(),
        Some(&runtime(DIRECT_CALL))
    );
}

#[tokio::test]
async fn each_address_without_a_holding_function_states_why() {
    let analysed = prepared().await;
    let containing = async |address| {
        let response = analysed
            .queries()
            .containing_function(ContainingFunctionRequest {
                input: analysed.input.clone(),
                address: queried(&runtime(address)).into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        let entries: Vec<_> = response.functions.iter().map(|found| found.entry).collect();
        (response.placement.as_known().unwrap(), entries)
    };

    assert_eq!(
        containing(CALLEE).await,
        (
            AddressPlacement::ADDRESS_PLACEMENT_FILE_BACKED,
            vec![CALLEE]
        )
    );
    assert_eq!(
        containing(SLOT).await,
        (AddressPlacement::ADDRESS_PLACEMENT_FILE_BACKED, Vec::new())
    );
    assert_eq!(
        containing(ZERO_FILLED).await,
        (
            AddressPlacement::ADDRESS_PLACEMENT_WITHOUT_FILE_BYTES,
            Vec::new()
        )
    );
    assert_eq!(
        containing(OUTSIDE).await,
        (
            AddressPlacement::ADDRESS_PLACEMENT_OUTSIDE_IMAGE,
            Vec::new()
        )
    );
}

#[tokio::test]
async fn a_decision_marks_an_excluded_relation_adds_an_asserted_row_and_cites_its_claim() {
    let analysed = prepared().await;
    let mut first_page = request(&analysed, &runtime(SLOT));
    first_page.page_size = 1;
    let token = to(&analysed, first_page.clone()).await.next_page_token;

    let excluded = analysed
        .decide(
            runtime(SLOT_CALL),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED,
            ),
        )
        .await;
    let asserted = analysed
        .decide(
            runtime(CALLEE),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
            ),
        )
        .await;

    first_page.page_token = token;
    let stale = analysed.queries().references_to(first_page).await;
    assert_eq!(code_of(stale), ErrorCode::Aborted);
    let response = to(&analysed, request(&analysed, &runtime(SLOT))).await;
    let found: Vec<_> = response
        .references
        .iter()
        .map(|row| {
            (
                row.source.as_option().unwrap().address,
                row.kind.as_known().unwrap(),
                relations(row),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                SLOT_CALL,
                ReferenceKind::REFERENCE_KIND_CALL_THROUGH_SLOT,
                vec![
                    (
                        CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                        RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM,
                        Vec::new(),
                        vec![excluded],
                    ),
                    recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_DATA),
                ],
            ),
            (
                IMMEDIATE_PUSH,
                ReferenceKind::REFERENCE_KIND_DATA_IMMEDIATE,
                vec![recorded(CrossReferenceKind::CROSS_REFERENCE_KIND_DATA)],
            ),
            (
                CALLEE,
                ReferenceKind::REFERENCE_KIND_DATA,
                vec![(
                    CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
                    RowSupport::ROW_SUPPORT_CLAIM,
                    vec![asserted],
                    Vec::new(),
                )],
            ),
        ]
    );
}

#[tokio::test]
async fn an_address_without_its_number_or_its_stage_is_refused_by_the_flag_it_lacks() {
    let analysed = prepared().await;
    let without_number = QueriedAddress {
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        ..Default::default()
    };
    let without_stage = QueriedAddress {
        address: Some(SLOT),
        ..Default::default()
    };

    for (address, flag) in [
        (without_number, "--address-address"),
        (without_stage, "--address-stage"),
    ] {
        let refusal = analysed
            .queries()
            .references_to(ReferencesRequest {
                input: analysed.input.clone(),
                address: address.into(),
                ..Default::default()
            })
            .await
            .err()
            .unwrap();

        assert_eq!(refusal.code, ErrorCode::InvalidArgument);
        let message = refusal.message.unwrap();
        assert!(message.contains(flag), "{message}");
    }
}

#[tokio::test]
async fn file_offset_zero_is_a_number_like_any_other() {
    let analysed = prepared().await;
    let first_byte = StagedAddress {
        stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
        address: 0,
        ..Default::default()
    };

    let response = to(&analysed, request(&analysed, &first_byte)).await;

    assert!(response.address.as_option().is_some());
}

#[tokio::test]
async fn a_token_of_one_direction_does_not_continue_the_other() {
    let analysed = prepared().await;
    let mut first_page = request(&analysed, &runtime(SLOT));
    first_page.page_size = 1;
    first_page.page_token = to(&analysed, first_page.clone()).await.next_page_token;

    let refusal = analysed.queries().references_from(first_page).await;

    assert_eq!(code_of(refusal), ErrorCode::Aborted);
}
