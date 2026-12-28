use super::*;
use connectrpc::CodecFormat;
use precision_contract::precision::analysis::v1::ListNativeClaimOwnersResponse;

fn response(
    items: Vec<String>,
    refusals: Vec<PageRefusal>,
    token: String,
) -> ListNativeClaimOwnersResponse {
    ListNativeClaimOwnersResponse {
        namespaces: items,
        refusals,
        next_page_token: token,
        ..Default::default()
    }
}

#[test]
fn projected_vector_growth_retires_each_replaced_capacity() {
    const ITEM_BYTES: usize = 32;
    let bounds = precision_resource_bounds::ResourceBounds::builder()
        .pass_memory_bytes((12 * ITEM_BYTES) as u64)
        .build();
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let mut budget = PassBudget::new(&context);
    let mut rows = Vec::<[u8; ITEM_BYTES]>::new();
    let mut capacity = None;
    for _ in 0..5 {
        reserve_projected_item(&mut rows, &mut capacity, 8, &mut budget).unwrap();
        rows.push([0; ITEM_BYTES]);
    }
    assert_eq!(rows.capacity(), 8);
    budget.check_payload(4 * ITEM_BYTES).unwrap();
    drop(rows);
    drop(capacity);
    budget.check_payload(12 * ITEM_BYTES).unwrap();
}

#[test]
fn projected_items_keep_the_same_refusal_and_continuation_contract() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let fitter = PageFitter {
            limit: 3,
            cap: 300,
            encoding,
            item_field: "namespaces",
        };
        let items = vec!["x".repeat(2000), "small".to_owned()];
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        PageFitter::admit_projection::<String>(items.len(), &mut budget).unwrap();
        let identities = vec!["first".to_owned(), "second".to_owned()];
        let page = fitter
            .fit_projected_with_budget(items, identities, &(), response, &mut budget)
            .unwrap();
        assert_eq!(page.refusals.len(), 1);
        assert_eq!(page.refusals[0].item_id, "first");
        assert_eq!(page.namespaces, ["small"]);
        assert!(encoding.length(&page).unwrap() <= fitter.cap);
    }
}

#[test]
fn a_limit_below_the_empty_envelope_or_one_refusal_returns_a_resource_failure() {
    let encoding = ResponseEncoding::new(CodecFormat::Json);
    let fitter = PageFitter {
        limit: 1000,
        cap: 1,
        encoding,
        item_field: "namespaces",
    };
    let empty = fitter
        .fit::<String, _, _, _>(&[], &(), String::clone, String::clone, response)
        .unwrap_err();
    assert_eq!(empty.code, ErrorCode::ResourceExhausted);
    let failed = fitter
        .fit(
            &["oversized".to_owned()],
            &(),
            String::clone,
            String::clone,
            response,
        )
        .unwrap_err();
    assert_eq!(failed.code, ErrorCode::ResourceExhausted);
}

#[test]
fn refusal_bytes_and_cursor_are_counted_and_only_emitted_refusals_advance() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let items: Vec<_> = (0..20)
            .map(|ordinal| ("x".repeat(2000), ordinal.to_string()))
            .collect();
        let cap = 300;
        let fitter = PageFitter {
            limit: 1000,
            cap,
            encoding,
            item_field: "namespaces",
        };
        let page = fitter
            .fit(
                &items,
                &(),
                |(text, _)| text.clone(),
                |(_, identity)| identity.clone(),
                response,
            )
            .unwrap();
        assert_eq!(page.namespaces, [] as [String; 0]);
        assert_ne!(page.refusals, []);
        assert!(page.refusals.len() < items.len());
        assert!(encoding.length(&page).unwrap() <= cap);
        let token = PageToken::<()>::read(&page.next_page_token)
            .unwrap()
            .unwrap();
        assert_eq!(
            Some(&token.after),
            page.refusals.last().map(|refusal| &refusal.item_id)
        );
        for refusal in &page.refusals {
            let cursor = PageToken {
                binding: (),
                after: refusal.item_id.clone(),
            }
            .issue()
            .unwrap();
            let singleton = response(vec!["x".repeat(2000)], Vec::new(), cursor);
            assert_eq!(refusal.attempted, encoding.length(&singleton).unwrap());
            assert!(refusal.attempted > refusal.limit);
        }
    }
}
