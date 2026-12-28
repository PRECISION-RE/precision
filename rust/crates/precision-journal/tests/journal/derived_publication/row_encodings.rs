//! Golden digests of the logical payload rows of every kind, written for a fixed namespace.
//! Complete physical source keys, production and control encodings have a fixed literal fixture in the staging tests.
//!
//! The layout control tag names the representation of every persisted derived row the control governs. A change of
//! one of these encodings that is not additive replaces the tag in the same commit (decision D-W7R-1, condition C7);
//! a failure here is the reminder, and it prints the rows so that the new golden can be read off.

use precision_binary_model::InputIdentity;
use precision_reproducibility::ProviderVersion;
use precision_store::{Store as _, StoreRead as _, TableName};
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, publish_fixture_with_a_refusal};
use crate::common::Project;
use crate::common::native_publication::native_fixture;

/// Providers without declared semantics contribute their exact version to every namespace key.
const PINNED_PROVIDER_VERSION: &str = "0.0.23";

/// What a failing golden asks of its reader.
const REPLACE_THE_TAG: &str = "a persisted derived row changed its encoding: replace the layout control tag in the same commit (D-W7R-1 C7), then update this golden";

/// The number that follows `needle` in the canonical text of a row.
fn number_after(value: &[u8], needle: &[u8]) -> u64 {
    let start = value
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the row names the member")
        + needle.len();
    let digits: Vec<u8> = value[start..]
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect();
    String::from_utf8(digits).unwrap().parse().unwrap()
}

fn digest_of(rows: &[(Vec<u8>, Vec<u8>)]) -> String {
    let mut framed = Vec::new();
    for (key, value) in rows {
        framed.extend_from_slice(&u64::try_from(key.len()).unwrap().to_be_bytes());
        framed.extend_from_slice(key);
        framed.extend_from_slice(&u64::try_from(value.len()).unwrap().to_be_bytes());
        framed.extend_from_slice(value);
    }
    InputIdentity::of_content(&framed).to_string()
}

#[test]
fn the_item_rows_of_a_fixed_namespace_have_pinned_encodings() {
    let project = Project::new();
    let mut fixture = native_fixture(&call_then_memory_code());
    let version = ProviderVersion::new(PINNED_PROVIDER_VERSION).unwrap();
    fixture.recipe.decoder.version = version.clone();
    fixture.recipe.load_origin.version = version;
    publish_fixture_with_a_refusal(&project.journal, fixture);
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let rows = |table: &str| -> Vec<(Vec<u8>, Vec<u8>)> {
        store
            .read()
            .unwrap()
            .scan_from(TableName::new(table).unwrap(), &[], usize::MAX)
            .unwrap()
            .into_iter()
            .map(|row| (row.key().to_vec(), row.value().to_vec()))
            .collect()
    };
    let productions: Vec<(Vec<u8>, Vec<u8>)> = rows("derived-namespaces-g1")
        .into_iter()
        .filter(|(key, _)| key.len() == 64)
        .collect();
    assert_eq!(productions.len(), 1, "one complete current production");
    let (source, production) = &productions[0];
    let items = rows("derived-items-g1");
    assert!(
        items.iter().all(|(key, _)| key.starts_with(source)),
        "every physical item belongs to the pinned production"
    );
    let by_kind = |tag: u8| -> Vec<(Vec<u8>, Vec<u8>)> {
        items
            .iter()
            .filter(|(key, _)| key[64] == tag)
            .map(|(key, value)| ([&key[..32], &key[64..]].concat(), value.clone()))
            .collect()
    };

    assert_eq!(
        number_after(production, b"\"memory\":"),
        items
            .iter()
            .map(|(_, value)| u64::try_from(value.len()).unwrap())
            .sum::<u64>(),
        "the pinned header is the one the writer built: its memory is the sum of the stored item value lengths"
    );

    let observed = [
        ("claims", digest_of(&by_kind(1))),
        ("reads", digest_of(&by_kind(2))),
        ("references", digest_of(&by_kind(3))),
        ("return reads", digest_of(&by_kind(4))),
        ("return queries", digest_of(&by_kind(5))),
        ("refusals", digest_of(&by_kind(6))),
    ];

    let pinned: [(&str, &str); 6] = [
        (
            "claims",
            "2d697c39db232b63149f566565f322bf310e6af09c22ae2b809ddd2522eed2d1",
        ),
        (
            "reads",
            "4a8c391c8e7b2e19fe1b63e89455d5386ffbd76a5843a7a2c2747ba9cbc4d235",
        ),
        (
            "references",
            "c4af3870abe24247e78293a9749d986ddb57a6ca54907003b1a80d59d6d5b9e9",
        ),
        (
            "return reads",
            "ec13a2ff453f535f0d0dc811174fccfd50ebadd837827b49c470427fc7959949",
        ),
        (
            "return queries",
            "a7f33e3e6661d68a483eb24a57e69482910d813534b62661835515c5f14068e7",
        ),
        (
            "refusals",
            "0807f5d0544ca8df36463c40ea79dde3a28131957feb0d493abf9844a12cdd9e",
        ),
    ];
    assert_eq!(
        observed.map(|(label, digest)| (label, digest)),
        pinned.map(|(label, digest)| (label, digest.to_owned())),
        "{REPLACE_THE_TAG}"
    );
}
