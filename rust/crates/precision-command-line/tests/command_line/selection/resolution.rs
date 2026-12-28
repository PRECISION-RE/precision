use clap::error::ErrorKind;
use serde_json::{Value, json};

use super::constants::{IDENTITY, RANKING};
use crate::support::{root, tree};

fn resolution_request(action: &[&str]) -> Result<Value, clap::Error> {
    let tree = tree();
    let mut arguments = vec![
        "precision",
        "resolve-conflict",
        "--conflict-id",
        IDENTITY,
        "--expected-revision",
        IDENTITY,
    ];
    arguments.extend_from_slice(action);
    let matches = root(&tree).try_get_matches_from(arguments)?;
    let (name, matches) = matches.subcommand().unwrap();
    let invocation = tree.invocation(name, matches).unwrap();
    Ok(serde_json::from_str(invocation.body()).unwrap())
}

fn actions() -> [Vec<&'static str>; 4] {
    [
        vec!["--pick-claim", IDENTITY],
        vec![
            "--entered-value-subject-address-input",
            IDENTITY,
            "--entered-value-subject-address-stage",
            "runtime-image",
            "--entered-value-subject-address-address",
            "0x401000",
            "--entered-value-value-name-name",
            "selected",
            "--entered-value-value-name-role",
            "primary",
        ],
        vec!["--keep-aliases-claim-ids", IDENTITY],
        vec![
            "--policy-combiner",
            "primary-with-aliases",
            "--policy-ranking",
            RANKING,
        ],
    ]
}

#[test]
fn each_resolution_action_selects_exactly_its_complete_wire_branch() {
    let expected = [
        json!({"pickClaim":IDENTITY}),
        json!({"enteredValue":{
            "subject":{"address":{"input":IDENTITY,"stage":"IMAGE_STAGE_RUNTIME_IMAGE","address":"4198400"}},
            "value":{"name":{"name":"selected","role":"NAME_ROLE_PRIMARY"}}
        }}),
        json!({"keepAliases":{"claimIds":[IDENTITY]}}),
        json!({"policy":{"combiner":"POLICY_COMBINER_PRIMARY_WITH_ALIASES","ranking":[{"source":"SOURCE_CLASS_FOREIGN_IMPORT"}]}}),
    ];
    for (arguments, mut expected) in actions().iter().zip(expected) {
        expected["conflictId"] = json!(IDENTITY);
        expected["expectedRevision"] = json!(IDENTITY);
        assert_eq!(resolution_request(arguments).unwrap(), expected);
    }
}

#[test]
fn all_distinct_resolution_action_pairs_conflict() {
    let actions = actions();
    for (left, right) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
        let mut arguments = actions[left].clone();
        arguments.extend_from_slice(&actions[right]);
        assert_eq!(
            resolution_request(&arguments).unwrap_err().kind(),
            ErrorKind::ArgumentConflict,
            "action pair {left}, {right}"
        );
    }
}

#[test]
fn resolution_requires_an_action_and_active_entered_value_choices() {
    assert_eq!(
        resolution_request(&[]).unwrap_err().kind(),
        ErrorKind::MissingRequiredArgument
    );
    for arguments in [
        vec!["--entered-value-value-comment", "selected"],
        vec!["--entered-value-subject-address-input", IDENTITY],
    ] {
        assert_eq!(
            resolution_request(&arguments).unwrap_err().kind(),
            ErrorKind::MissingRequiredArgument
        );
    }
    assert!(resolution_request(&["--pick-claim", IDENTITY]).is_ok());
}

#[test]
fn selected_subject_and_fact_alternatives_keep_their_own_exclusions() {
    let valid = actions()[1].clone();
    for additional in [
        vec!["--entered-value-subject-type-type-id", IDENTITY],
        vec!["--entered-value-value-comment", "different"],
    ] {
        let mut arguments = valid.clone();
        arguments.extend_from_slice(&additional);
        assert_eq!(
            resolution_request(&arguments).unwrap_err().kind(),
            ErrorKind::ArgumentConflict
        );
    }
}
