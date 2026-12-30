use precision_decimal_integer::MAX_SAFE_JSON_INTEGER;
use precision_project_format::EmissionError;

use super::{CandidateItemsError, CandidateMeasurement, JournalError};
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;

#[test]
fn the_last_index_entry_may_fill_but_never_exceed_the_safe_numeric_range() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let element = candidate.claims.first().unwrap().content().element();
    let held = (&candidate).into();
    let limit = u64::try_from(MAX_SAFE_JSON_INTEGER).unwrap();
    let finish = |prior_bytes| {
        let mut measured = CandidateMeasurement::new(namespace);
        measured.bytes = prior_bytes;
        assert!(
            measured
                .add_indexes(&element, &mut || Ok(()))
                .unwrap()
                .is_continue()
        );
        measured.finish(&held)
    };

    // Seed the previous total to exercise the final addition without allocating petabytes.
    let index_bytes = finish(0).unwrap().bytes;
    assert!(index_bytes > 0);
    let remaining = limit.checked_sub(index_bytes).unwrap();
    assert_eq!(finish(remaining).unwrap().bytes, limit);
    for total in [limit + 1, u64::MAX] {
        assert!(matches!(
            finish(total.checked_sub(index_bytes).unwrap()),
            Err(CandidateItemsError::Source(JournalError::Emission(
                EmissionError::UnsafeInteger {
                    negative: false,
                    magnitude,
                }
            ))) if magnitude == total
        ));
    }
}
