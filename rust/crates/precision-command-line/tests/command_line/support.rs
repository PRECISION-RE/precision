//! The tree of the embedded contract and a root command around it.

use clap::{ArgMatches, Command};
use precision_command_line::{CommandTree, Invocation};
use precision_contract_projection::{CliModel, DescriptorModel};

/// The tree of the operations of the contract this build embeds.
pub(crate) fn tree() -> CommandTree {
    let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
    CommandTree::new(CliModel::of(&model).unwrap())
}

/// The root command the binary builds around the subcommands of the tree.
pub(crate) fn root(tree: &CommandTree) -> Command {
    Command::new("precision").subcommands(tree.subcommands())
}

/// The invocation of the command line `arguments`, the first of which is the command.
pub(crate) fn invocation(arguments: &[&str]) -> Invocation {
    try_invocation(arguments).unwrap()
}

/// The invocation of the command line `arguments`, or the error clap or the tree gave.
pub(crate) fn try_invocation(arguments: &[&str]) -> Result<Invocation, String> {
    let tree = tree();
    let mut line = vec!["precision"];
    line.extend_from_slice(arguments);
    let matches: ArgMatches = root(&tree)
        .try_get_matches_from(line)
        .map_err(|error| error.to_string())?;
    let (name, sub) = matches.subcommand().unwrap();
    tree.invocation(name, sub)
        .map_err(|error| error.to_string())
}
