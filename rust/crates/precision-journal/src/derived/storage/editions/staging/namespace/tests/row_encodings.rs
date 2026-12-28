use std::fmt::Write as _;

use super::*;
use crate::schema::{LayoutControl, LayoutControlState, LayoutControlTag};

const REPLACE_THE_TAG: &str = "a governed immutable row changed its encoding: replace the layout control tag in the same commit (D-W7R-1 C7), then update this golden";

#[test]
fn every_immutable_row_and_source_key_has_a_pinned_production_encoding() {
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = consumed(ResourceBound::PassTimeBudget, 1234);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    let source = *prepared.location();
    let (header, old_rows) = namespace_parts(namespace, &candidate).unwrap();
    assert_eq!(prepared.measures().memory, header.memory);
    assert_eq!(
        header.memory,
        old_rows
            .iter()
            .filter(|row| row.role() == FamilyRole::Items)
            .map(|row| row.value().len() as u64)
            .sum::<u64>()
    );
    let control = NamespaceControl {
        observed: source.edition,
        confirmed: Some(source.edition),
        state: NamespaceState::Current,
    };
    prepared
        .stage(store.write().unwrap(), &tables, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("unexpected stop")
        .commit_with(|writer, _| {
            writer.put(
                tables.namespaces()?,
                namespace.identity().digest(),
                &encode_record(&control).unwrap(),
            )?;
            Ok::<_, JournalError>(())
        })
        .unwrap();

    let tag = LayoutControl::new(
        LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
        LayoutControlState::Initialized,
    );
    let mut actual = format!("layout-control\t{}\n", hex(&tag.encode()));
    for (table, rows) in snapshot(&store.read().unwrap()) {
        if !table.starts_with("derived-") {
            continue;
        }
        assert!(!rows.is_empty(), "the golden must hold actual {table} rows");
        writeln!(actual, "table\t{table}").unwrap();
        for row in rows {
            actual.push_str(&hex(row.key()));
            actual.push_str("\tvalue:");
            actual.push_str(std::str::from_utf8(row.value()).unwrap());
            actual.push('\n');
        }
    }
    assert_eq!(
        actual,
        include_str!("row_encodings.txt").replace("\r\n", "\n"),
        "{REPLACE_THE_TAG}"
    );
}

fn hex(bytes: &[u8]) -> String {
    base16ct::lower::encode_string(bytes)
}
