use clap::error::ErrorKind;
use serde_json::json;

use super::fixtures::{fixture_request, fixture_tree};
use crate::support::root;

#[test]
fn optional_oneofs_allow_absence_but_refuse_distinct_alternatives() {
    assert_eq!(fixture_request(&[]).unwrap(), json!({}));
    assert_eq!(
        fixture_request(&["--option", "selected"]).unwrap(),
        json!({"option":"selected"})
    );
    assert_eq!(
        fixture_request(&["--alternate", "0"]).unwrap(),
        json!({"alternate":"0"})
    );
    assert_eq!(
        fixture_request(&["--option", "selected", "--alternate", "0"])
            .unwrap_err()
            .kind(),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn same_named_sibling_choices_are_independent_and_defaults_remain_present() {
    root(&fixture_tree()).debug_assert();
    assert_eq!(
        fixture_request(&["--first-boolean", "false", "--second-number", "0"]).unwrap(),
        json!({"first":{"boolean":false},"second":{"number":"0"}})
    );
    for prefix in ["first", "second"] {
        let boolean = format!("--{prefix}-boolean");
        let number = format!("--{prefix}-number");
        assert_eq!(
            fixture_request(&[&boolean, "false", &number, "0"])
                .unwrap_err()
                .kind(),
            ErrorKind::ArgumentConflict
        );
    }
}

#[test]
fn required_choices_follow_optional_and_required_containing_messages() {
    assert_eq!(fixture_request(&[]).unwrap(), json!({}));
    for arguments in [
        vec!["--first-note", "selected"],
        vec!["--holder-annotation", "selected"],
        vec!["--first-present", "false"],
    ] {
        assert_eq!(
            fixture_request(&arguments).unwrap_err().kind(),
            ErrorKind::MissingRequiredArgument
        );
    }
    assert_eq!(
        fixture_request(&[
            "--holder-annotation",
            "selected",
            "--holder-inner-number",
            "0"
        ])
        .unwrap(),
        json!({"holder":{"annotation":"selected","inner":{"number":"0"}}})
    );
    assert_eq!(
        fixture_request(&["--first-number", "0", "--first-present", "false"]).unwrap(),
        json!({"first":{"number":"0","present":false}})
    );
}

#[test]
fn one_message_alternative_accepts_all_its_fields() {
    assert_eq!(
        fixture_request(&["--first-detail-name", "named", "--first-detail-enabled"]).unwrap(),
        json!({"first":{"detail":{"name":"named","enabled":true}}})
    );
}

#[test]
fn empty_recursive_repeated_and_map_messages_preserve_json_leaf_presence() {
    assert_eq!(
        fixture_request(&["--first-empty", "{}"]).unwrap(),
        json!({"first":{"empty":{}}})
    );
    assert_eq!(
        fixture_request(&["--first-recursive-child", r#"{"label":"nested"}"#]).unwrap(),
        json!({"first":{"recursive":{"child":{"label":"nested"}}}})
    );
    assert_eq!(
        fixture_request(&[
            "--first-number",
            "0",
            "--first-repeated",
            r#"{"label":"item"}"#,
            "--first-mapped",
            r#"key={"label":"mapped"}"#,
        ])
        .unwrap(),
        json!({"first":{"number":"0","repeated":[{"label":"item"}],"mapped":{"key":{"label":"mapped"}}}})
    );
}

#[test]
fn environment_selections_share_exclusivity_and_cli_precedence() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "selection::scoped::environment_child",
            "--ignored",
            "--nocapture",
        ])
        .env("PRECISION_ONEOF_PROBE_FIRST_NUMBER", "0")
        .env("PRECISION_ONEOF_PROBE_SECOND_DETAIL_ENABLED", "false")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("1 passed")
    );
}

#[test]
#[ignore = "invoked with isolated environment by the parent test"]
fn environment_child() {
    assert_eq!(
        fixture_request(&[]).unwrap(),
        json!({"first":{"number":"0"},"second":{"detail":{"enabled":false}}})
    );
    assert_eq!(
        fixture_request(&["--first-number", "9"]).unwrap(),
        json!({"first":{"number":"9"},"second":{"detail":{"enabled":false}}})
    );
    assert_eq!(
        fixture_request(&["--first-boolean", "false"])
            .unwrap_err()
            .kind(),
        ErrorKind::ArgumentConflict
    );
}
