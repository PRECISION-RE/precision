use std::collections::BTreeSet;

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{ClaimId, CrossReferenceKind};

use super::ClaimOverlay;
use crate::query::RowSupport;
use crate::query::overlay::{ClaimedCoverage, Closure};

fn claim(text: &str) -> ClaimId {
    text.repeat(32).parse().unwrap()
}

const fn address(value: u64) -> VirtualAddress {
    VirtualAddress::new(value)
}

const fn runtime(value: u64) -> StageAddress {
    StageAddress::RuntimeImage(address(value))
}

fn coverage(bodies: &[&[(u64, u64)]], stating: &str) -> ClaimedCoverage {
    ClaimedCoverage {
        bodies: bodies
            .iter()
            .map(|ranges| {
                ranges
                    .iter()
                    .map(|&(start, length)| (address(start), length))
                    .collect()
            })
            .collect(),
        claims: BTreeSet::from([claim(stating)]),
        tied: false,
    }
}

#[test]
fn one_claimed_body_is_claimed_and_two_or_a_tie_are_contested() {
    assert_eq!(
        coverage(&[&[(0x10, 4)]], "aa").support(),
        RowSupport::Claimed
    );
    assert_eq!(
        coverage(&[&[(0x10, 4)], &[(0x10, 8)]], "aa").support(),
        RowSupport::Contested
    );
    let mut tied = coverage(&[&[(0x10, 4)]], "aa");
    tied.tied = true;
    assert_eq!(tied.support(), RowSupport::Contested);
}

#[test]
fn any_claimed_body_holds_its_bytes_and_no_other() {
    let coverage = coverage(&[&[(0x10, 4)], &[(0x20, 2)]], "aa");

    for held in [0x10, 0x13, 0x21] {
        assert!(coverage.holds(address(held)), "{held:#x}");
    }
    for free in [0x0f, 0x14, 0x22] {
        assert!(!coverage.holds(address(free)), "{free:#x}");
    }
}

#[test]
fn claimed_coverage_replaces_report_blocks_and_a_contested_one_keeps_them() {
    let mut overlay = ClaimOverlay::default();
    overlay
        .coverage
        .insert(address(0x10), coverage(&[&[(0x10, 4)]], "aa"));
    overlay
        .coverage
        .insert(address(0x30), coverage(&[&[(0x30, 4)], &[(0x30, 8)]], "bb"));

    let report = [address(0x10), address(0x30), address(0x50)];
    let held = overlay.holding(&report, address(0x40));

    assert_eq!(
        held,
        [
            (address(0x30), RowSupport::Contested, vec![claim("bb")]),
            (address(0x50), RowSupport::ReportCandidate, Vec::new()),
        ]
    );
}

#[test]
fn a_closed_set_excludes_what_it_leaves_out_of_its_relation_only() {
    let mut overlay = ClaimOverlay::default();
    overlay.closures.insert(
        (runtime(0x10), CrossReferenceKind::Call),
        vec![Closure {
            members: BTreeSet::from([runtime(0x20)]),
            claims: vec![claim("cc")],
        }],
    );
    let out = |relation, destination: Option<u64>| {
        overlay
            .closed_out(runtime(0x10), relation, destination.map(runtime))
            .collect::<Vec<_>>()
    };

    assert_eq!(out(CrossReferenceKind::Call, Some(0x30)), [claim("cc")]);
    assert_eq!(out(CrossReferenceKind::Call, None), [claim("cc")]);
    assert_eq!(out(CrossReferenceKind::Call, Some(0x20)).len(), 0);
    assert_eq!(out(CrossReferenceKind::Jump, Some(0x30)).len(), 0);
}
