use precision_binary_model::VirtualAddress;
use precision_decoder::AddressOperandKind;
use precision_static_analysis::{DataReference, StaticAnalysis, StringCandidate, StringEncoding};

use super::StringSearch;
use crate::query::TextFilter;
use crate::query::budget_fixture::with_budget;

fn candidate(
    address: u64,
    encoding: StringEncoding,
    text: &str,
    sources: &[u64],
) -> StringCandidate {
    StringCandidate::builder()
        .address(VirtualAddress::new(address))
        .encoding(encoding)
        .text(text.to_owned())
        .references(
            sources
                .iter()
                .map(|&source| {
                    DataReference::builder()
                        .source(VirtualAddress::new(source))
                        .target(VirtualAddress::new(address))
                        .kind(AddressOperandKind::Immediate)
                        .build()
                })
                .collect(),
        )
        .build()
}

fn report() -> StaticAnalysis {
    StaticAnalysis::builder()
        .functions(Vec::new())
        .references(Vec::new())
        .diagnostics(Vec::new())
        .strings(vec![
            candidate(0x30, StringEncoding::Ascii, "Main.cpp", &[1]),
            candidate(0x10, StringEncoding::Utf16Le, "other.cpp", &[2, 2, 3]),
            candidate(0x10, StringEncoding::Ascii, "render", &[4]),
        ])
        .build()
}

fn keys(
    search: &StringSearch<'_>,
    after: Option<(u64, StringEncoding)>,
) -> Vec<(u64, StringEncoding)> {
    let report = report();
    with_budget(|budget| {
        search
            .matches(
                &report,
                after.map(|(address, encoding)| (VirtualAddress::new(address), encoding)),
                usize::MAX,
                budget,
            )
            .unwrap()
            .iter()
            .map(|found| (found.address.get(), found.encoding))
            .collect()
    })
}

#[test]
fn every_string_is_listed_by_address_and_then_encoding() {
    assert_eq!(
        keys(&StringSearch::default(), None),
        [
            (0x10, StringEncoding::Ascii),
            (0x10, StringEncoding::Utf16Le),
            (0x30, StringEncoding::Ascii),
        ]
    );
}

#[test]
fn a_literal_is_matched_case_sensitively_within_the_text() {
    let search = StringSearch::builder()
        .filter(TextFilter::Literal(".cpp"))
        .build();
    assert_eq!(
        keys(&search, None),
        [
            (0x10, StringEncoding::Utf16Le),
            (0x30, StringEncoding::Ascii)
        ]
    );
    let search = StringSearch::builder()
        .filter(TextFilter::Literal("main"))
        .build();
    assert_eq!(keys(&search, None).len(), 0);
}

#[test]
fn an_encoding_keeps_only_its_own_strings() {
    let search = StringSearch::builder()
        .encoding(StringEncoding::Utf16Le)
        .build();
    assert_eq!(keys(&search, None), [(0x10, StringEncoding::Utf16Le)]);
}

#[test]
fn a_continuation_starts_strictly_after_its_key() {
    assert_eq!(
        keys(
            &StringSearch::default(),
            Some((0x10, StringEncoding::Ascii))
        ),
        [
            (0x10, StringEncoding::Utf16Le),
            (0x30, StringEncoding::Ascii)
        ]
    );
}

#[test]
fn an_instruction_carrying_the_address_twice_is_counted_once() {
    let report = report();
    let search = StringSearch::builder()
        .filter(TextFilter::Literal("other"))
        .build();
    with_budget(|budget| {
        let found = search.matches(&report, None, 1, budget).unwrap();
        assert_eq!(found[0].referencing_instructions, 2);
    });
}
