//! Native claims carry no dependency list: the namespace certificate holds the reads.
//!
//! The call-chain image has a call to a mapped target reached from the entry, a call to a mapped
//! target reached only from the extra entry, and a call to an unmapped address.

use super::super::support::{counting_parts, open};
use super::support::selected_native;
use crate::support::{TestOperations, Workspace, human};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    ClaimStanding, FactKey, FactValue, Membership, NamespaceId, ReadObservation, ReadSelector,
    ReferenceAssertion,
};
use precision_resource_bounds::ResourceBounds;
use std::collections::BTreeSet;
use std::sync::{Arc, atomic::AtomicUsize};

/// Offset of the extra entry: the code there calls the mapped target at `+0x30`.
const EXTRA_ENTRY_OFFSET: u64 = 0x28;
/// Absolute address outside every section of the image.
const UNMAPPED_TARGET: u64 = 0x0050_0000;
/// Runtime address of the byte after the unmapped call at `+0x30`.
const UNMAPPED_CALL_END: u64 = precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x35;

fn call_chain_code() -> Vec<u8> {
    let mut code = vec![0xcc; 0x36];
    code[..0x0b].copy_from_slice(&[0xe8, 0x1b, 0, 0, 0, 0xa1, 0x28, 0x10, 0x40, 0, 0xc3]);
    code[0x20] = 0xc3;
    code[0x28..0x2e].copy_from_slice(&[0xe8, 0x03, 0, 0, 0, 0xc3]);
    let relative = UNMAPPED_TARGET
        .wrapping_sub(UNMAPPED_CALL_END)
        .to_le_bytes();
    code[0x30] = 0xe8;
    code[0x31..0x35].copy_from_slice(&relative[..4]);
    code[0x35] = 0xc3;
    code
}

fn call_chain_image() -> Vec<u8> {
    let mut bytes = precision_fixtures::small_image();
    let code = call_chain_code();
    let position = bytes
        .windows(precision_fixtures::SMALL_IMAGE_CODE.len())
        .position(|window| window == precision_fixtures::SMALL_IMAGE_CODE)
        .unwrap();
    bytes[position..position + code.len()].copy_from_slice(&code);
    bytes
}

fn extra_entry() -> VirtualAddress {
    VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + EXTRA_ENTRY_OFFSET)
}

fn fact_keys(observations: &[ReadObservation]) -> BTreeSet<FactKey> {
    observations
        .iter()
        .filter_map(|observation| match observation.selector() {
            ReadSelector::Fact { fact } => Some(*fact),
            _ => None,
        })
        .collect()
}

/// Operations over the call-chain image with the namespace of the entry alone and the namespace
/// of the entry with the extra entry, in that order.
fn call_chain_namespaces(
    workspace: &Workspace,
) -> (TestOperations, InputIdentity, NamespaceId, NamespaceId) {
    let operations = open(
        workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("call-chain.exe");
    std::fs::write(&path, call_chain_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-claim-identity", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity();
    let base = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native analysis completed")
        .namespace;
    let extended = operations
        .produce_native(input, &[extra_entry()], 4)
        .unwrap()
        .continue_value()
        .expect("native analysis completed")
        .namespace;
    (operations, input, base, extended)
}

#[test]
fn native_claims_carry_no_dependency_list_while_the_certificate_keeps_the_reads() {
    let workspace = Workspace::new();
    let (operations, _input, namespace) = selected_native(&workspace);
    let scope = crate::support::complete_status(&operations)
        .unwrap()
        .catalog
        .namespaces[&namespace]
        .clone();
    assert_ne!(scope.claims().unwrap_or_default(), []);
    assert!(
        scope
            .claims()
            .unwrap_or_default()
            .iter()
            .all(|claim| claim.content().dependencies().is_empty())
    );
    assert_ne!(scope.reads().unwrap().observations(), []);
}

/// Each block calls the next one and reads the same address. One final function only returns.
/// Blocks added between 32 and 128 have four-digit file offsets at this image's section alignment.
fn chain_summary(blocks: usize) -> precision_journal::NamespaceSummary {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let (path, input) =
        workspace.write_image_with_code("chain.exe", &super::large_fixture::chained_code(blocks));
    operations
        .load_input(&path, &human("native-claim-sizing", "alice"))
        .unwrap()
        .continue_value()
        .expect("load completed");
    let produced = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed");
    assert_eq!(produced.analysis.report().functions.len(), blocks + 1);
    let mut headers = operations
        .namespace_summary_page(None, None, 1)
        .unwrap()
        .continue_value()
        .expect("namespace summary completed");
    let header = headers.items.pop().expect("published namespace");
    assert_eq!(header.namespace, produced.namespace);
    assert!(header.bytes_verified);
    assert_eq!(header.read_rows, blocks as u64 + 1);
    let claims = operations
        .namespace_claims_page(produced.namespace, None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("native claims completed");
    assert_eq!(claims.items.len() as u64, header.claim_rows);
    assert!(header.claim_rows > 0);
    for claim in claims.items {
        assert_eq!(claim.content().dependencies().len(), 0);
    }
    header
}

#[test]
fn doubling_a_uniform_call_chain_adds_only_the_new_blocks_to_the_stored_catalogue() {
    // Compare the increments to remove the fixed cost of the terminal function and the shared read.
    let [base, doubled, quadrupled] = [32, 64, 128].map(chain_summary);
    for [first, second, third] in [
        [base.claim_rows, doubled.claim_rows, quadrupled.claim_rows],
        [base.bytes, doubled.bytes, quadrupled.bytes],
        [base.memory, doubled.memory, quadrupled.memory],
    ] {
        assert!(second > first);
        assert_eq!(third - second, 2 * (second - first));
    }
}

#[test]
fn the_certificate_keeps_every_fact_enumeration_and_unmapped_read() {
    let workspace = Workspace::new();
    let (operations, _input, _base, extended) = call_chain_namespaces(&workspace);
    let scope = crate::support::complete_status(&operations)
        .unwrap()
        .catalog
        .namespaces[&extended]
        .clone();
    let observed = scope.reads().unwrap().observations();
    assert!(
        observed
            .iter()
            .any(|observation| matches!(observation.selector(), ReadSelector::Enumeration { .. }))
    );
    assert!(
        observed
            .iter()
            .any(|observation| matches!(observation.selector(), ReadSelector::Unmapped { .. }))
    );
    assert_ne!(fact_keys(observed), BTreeSet::new());
}

#[test]
fn native_claim_ids_survive_a_moved_fact_read_key_set_within_one_producer_version() {
    let workspace = Workspace::new();
    let (operations, _input, base, extended) = call_chain_namespaces(&workspace);
    let status = crate::support::complete_status(&operations).unwrap();
    let base_scope = status.catalog.namespaces[&base].clone();
    let extended_scope = status.catalog.namespaces[&extended].clone();
    let base_keys = fact_keys(base_scope.reads().unwrap().observations());
    let extended_keys = fact_keys(extended_scope.reads().unwrap().observations());
    assert_ne!(base_keys, extended_keys);
    assert!(extended_keys.is_superset(&base_keys));
    assert_ne!(base_scope.claims().unwrap_or_default(), []);
    for claim in base_scope.claims().unwrap_or_default() {
        assert!(
            extended_scope
                .claims()
                .unwrap_or_default()
                .iter()
                .any(|other| other.id() == claim.id())
        );
    }
}

#[test]
fn a_human_decision_supersedes_a_native_claim_rederived_after_the_key_set_moved() {
    let workspace = Workspace::new();
    let (operations, input, _base, extended) = call_chain_namespaces(&workspace);
    let who = human("native-claim-identity", "carol");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed")
        .revision();
    operations
        .select_native_analysis(input, &[extra_entry()], 4, revision, &who)
        .unwrap()
        .continue_value()
        .expect("native selection completed");
    let scope = crate::support::complete_status(&operations)
        .unwrap()
        .catalog
        .namespaces[&extended]
        .clone();
    let native = scope
        .claims()
        .unwrap_or_default()
        .iter()
        .find(|claim| matches!(claim.content().value(), FactValue::CrossReferences { .. }))
        .unwrap()
        .clone();
    let FactValue::CrossReferences { assertion } = native.content().value() else {
        panic!("the selected namespace must hold a cross reference")
    };
    let standings = |operations: &TestOperations| {
        operations
            .element_facts(native.content().element())
            .unwrap()
            .continue_value()
            .expect("facts completed")
            .iter()
            .filter_map(|fact| fact.standings().get(&native.id()).copied())
            .collect::<Vec<ClaimStanding>>()
    };
    assert!(standings(&operations).contains(&ClaimStanding::Effective));
    operations
        .decide_fact(
            native.content().element(),
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(assertion.reference())
                    .membership(Membership::Excluded)
                    .build(),
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert!(
        standings(&operations)
            .iter()
            .all(|standing| *standing != ClaimStanding::Effective)
    );
}
