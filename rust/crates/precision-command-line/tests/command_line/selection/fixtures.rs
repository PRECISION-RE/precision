use std::path::Path;

use precision_command_line::CommandTree;
use precision_contract_projection::{CliModel, DescriptorModel, SourceInfo, SourceSet};
use serde_json::Value;

use super::constants::SELECTION_SOURCE;
use crate::support::root;

pub(super) fn fixture_tree() -> CommandTree {
    let sources = SourceSet::new()
        .with_directory(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto"))
        .with_virtual_file("selection.proto", SELECTION_SOURCE);
    let compiled = sources
        .compile(&["selection.proto"], SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    CommandTree::new(CliModel::of(&model).unwrap())
}

pub(super) fn fixture_request(arguments: &[&str]) -> Result<Value, clap::Error> {
    let tree = fixture_tree();
    let mut command = vec!["precision", "oneof-probe"];
    command.extend_from_slice(arguments);
    let matches = root(&tree).try_get_matches_from(command)?;
    let (name, arguments) = matches.subcommand().unwrap();
    let invocation = tree.invocation(name, arguments).unwrap();
    Ok(serde_json::from_str(invocation.body()).unwrap())
}
