//! One subcommand per operation of the registry, each argument with its environment variant.

use precision_registry::OperationRegistry;

use crate::support::{root, tree};

#[test]
fn the_tree_has_one_subcommand_per_registry_operation_named_as_the_registry_names_it() {
    let registry = OperationRegistry::embedded().unwrap();
    let tree = tree();

    let mut subcommands: Vec<String> = tree
        .subcommands()
        .iter()
        .map(|command| command.get_name().to_owned())
        .collect();
    let mut operations: Vec<String> = registry
        .operations()
        .iter()
        .map(|operation| operation.cli_name().to_owned())
        .collect();
    subcommands.sort();
    operations.sort();

    assert_eq!(subcommands, operations);
}

#[test]
fn only_paged_operations_offer_a_single_page() {
    let tree = tree();
    for command in tree.subcommands() {
        let has_flag = command
            .get_arguments()
            .any(|arg| arg.get_long() == Some("single-page"));
        assert_eq!(
            has_flag,
            tree.command(command.get_name()).unwrap().paged(),
            "{}",
            command.get_name()
        );
    }
}

#[test]
fn the_command_definition_is_consistent() {
    root(&tree()).debug_assert();
}

#[test]
fn every_argument_of_every_command_declares_its_environment_variant_under_the_prefix_of_the_binary()
{
    let tree = tree();
    let mut seen = 0;

    for command in tree.subcommands() {
        for argument in command.get_arguments() {
            if argument.get_id().as_str() == "help" {
                continue;
            }
            let variable = argument
                .get_env()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let expected_prefix = format!(
                "PRECISION_{}_",
                command.get_name().to_ascii_uppercase().replace('-', "_")
            );
            assert!(
                variable.starts_with(&expected_prefix),
                "--{} of {} has no variant under {expected_prefix}: {variable:?}",
                argument.get_id(),
                command.get_name()
            );
            seen += 1;
        }
    }
    assert!(seen > 20, "only {seen} arguments were checked");
}

#[test]
fn the_help_of_each_query_says_that_the_analysis_comes_first_with_its_summary_view() {
    let tree = tree();
    let commands = tree.subcommands();

    for name in [
        "list-functions",
        "search-strings",
        "references-to",
        "references-from",
        "containing-function",
        "disassemble-function",
        "disassemble-range",
    ] {
        let about = commands
            .iter()
            .find(|command| command.get_name() == name)
            .and_then(clap::Command::get_about)
            .unwrap()
            .to_string();
        assert!(
            about.contains("analyze-static") && about.contains("summary view"),
            "{name}: {about}"
        );
    }
}

#[test]
fn the_element_of_a_rename_is_given_by_three_flat_arguments() {
    let tree = tree();
    let commands = tree.subcommands();
    let rename = commands
        .iter()
        .find(|command| command.get_name() == "rename-function")
        .unwrap();

    let mut names: Vec<&str> = rename
        .get_arguments()
        .map(|argument| argument.get_id().as_str())
        .filter(|name| *name != "help")
        .collect();
    names.sort_unstable();

    assert_eq!(
        names,
        [
            "element-address",
            "element-input",
            "element-stage",
            "new-name"
        ]
    );
}

#[test]
fn an_enumeration_offers_its_values_without_the_undeclared_one() {
    let tree = tree();
    let commands = tree.subcommands();
    let rename = commands
        .iter()
        .find(|command| command.get_name() == "rename-function")
        .unwrap();
    let stage = rename
        .get_arguments()
        .find(|argument| argument.get_id().as_str() == "element-stage")
        .unwrap();

    let mut values: Vec<String> = stage
        .get_possible_values()
        .iter()
        .map(|value| value.get_name().to_owned())
        .collect();
    values.sort();

    assert_eq!(values, ["file-image", "runtime-image"]);
}
