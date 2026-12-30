use std::cell::Cell;
use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::Claim;
use precision_project_format::{SourceDocument, encode_record};
use precision_resource_bounds::{ResourceBounds, ScopedMemory};

use super::stored_roots::{MODES, cell, content_with_analysis, inline_entry, referenced_entry};
use super::{ACCEPTED, source_parity};

#[test]
fn replay_keeps_each_untagged_choice_between_siblings_in_both_orders() {
    let mut keys: [&[u8]; 3] = [b"alpha", b"beta", b"gamma"];
    keys.sort_by_key(|key| inline_entry(key, b"store").namespace());
    for first_inline in [true, false] {
        let entries = keys
            .iter()
            .enumerate()
            .map(|(index, key)| {
                if (index % 2 == 0) == first_inline {
                    inline_entry(key, b"store")
                } else {
                    referenced_entry(key, b"store")
                }
            })
            .collect();
        let claim = Claim::new(content_with_analysis(entries));
        for bytes in [
            encode_record(&claim).unwrap(),
            serde_json::to_vec_pretty(&claim).unwrap(),
        ] {
            cell::<Claim>(&bytes, ACCEPTED);
            assert_checked_replay(&bytes, &claim);
        }
    }
}

fn assert_checked_replay(bytes: &[u8], claim: &Claim) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let calls = Cell::new(0);
    let checkpoint = || {
        calls.set(calls.get() + 1);
        Ok::<_, Infallible>(())
    };
    let ControlFlow::Continue(document) =
        SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("unexpected stop before replay")
    };
    for mode in MODES {
        let before = calls.get();
        source_parity::assert_projection::<Claim, _>(&document, claim, &[mode]);
        assert!(calls.get() > before);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
