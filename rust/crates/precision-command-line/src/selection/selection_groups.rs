use std::collections::BTreeMap;

use clap::{ArgGroup, Command};
use precision_contract_projection::CliArgument;

use crate::leaf_argument::LeafArgument;

/// Oneof branch exclusivity and presence requirements for expanded command arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SelectionGroups;

impl SelectionGroups {
    /// Applies selection constraints after every leaf argument has been registered.
    pub(crate) fn apply(command: Command, arguments: &[CliArgument]) -> Command {
        Self::within(command, arguments, "", "", None)
    }

    fn within(
        mut command: Command,
        arguments: &[CliArgument],
        prefix: &str,
        path: &str,
        triggering_leaves: Option<&[String]>,
    ) -> Command {
        let mut groups: BTreeMap<&str, Vec<&CliArgument>> = BTreeMap::new();
        for argument in arguments {
            if let Some(name) = argument.exclusive_group() {
                groups.entry(name).or_default().push(argument);
            }
        }
        for (name, alternatives) in groups {
            let group = format!("oneof:{path}:{name}");
            let branches: Vec<_> = alternatives
                .iter()
                .map(|argument| format!("{group}:{}", argument.field()))
                .collect();
            let mut members = Vec::new();
            for (argument, branch) in alternatives.iter().zip(&branches) {
                let leaves = Self::leaves(argument, prefix);
                members.extend(leaves.iter().cloned());
                command = command.group(
                    ArgGroup::new(branch.clone())
                        .args(leaves)
                        .multiple(true)
                        .conflicts_with_all(
                            branches.iter().filter(|other| *other != branch).cloned(),
                        ),
                );
            }
            let required = alternatives
                .iter()
                .any(|argument| argument.exclusive_group_required());
            command = command.group(
                ArgGroup::new(group.clone())
                    .args(members)
                    .multiple(true)
                    .required(required && triggering_leaves.is_none()),
            );
            if required && let Some(triggers) = triggering_leaves {
                command = command.mut_args(|argument| {
                    if triggers
                        .iter()
                        .any(|trigger| trigger == argument.get_id().as_str())
                    {
                        argument.requires(group.clone())
                    } else {
                        argument
                    }
                });
            }
        }
        for argument in arguments {
            if LeafArgument::expands(argument) {
                let leaves = Self::leaves(argument, prefix);
                let triggers =
                    if argument.message_required() && argument.exclusive_group().is_none() {
                        triggering_leaves
                    } else {
                        Some(leaves.as_slice())
                    };
                command = Self::within(
                    command,
                    argument.members(),
                    &format!("{prefix}{}-", argument.name()),
                    &format!("{path}.{}", argument.field()),
                    triggers,
                );
            }
        }
        command
    }

    fn leaves(argument: &CliArgument, prefix: &str) -> Vec<String> {
        LeafArgument::of(std::slice::from_ref(argument), prefix)
            .into_iter()
            .map(|leaf| leaf.id().to_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use clap::{Arg, Command, error::ErrorKind};
    use precision_contract_projection::{ArgumentKind, Cardinality, CliArgument};

    use super::SelectionGroups;

    #[test]
    fn root_selection_counts_explicit_defaults_and_rejects_both_alternatives() {
        let arguments: Vec<_> = [
            ("flag", ArgumentKind::Boolean),
            ("number", ArgumentKind::Unsigned64),
        ]
        .into_iter()
        .map(|(name, kind)| {
            CliArgument::builder()
                .name(name.to_owned())
                .field(name.to_owned())
                .json_name(name.to_owned())
                .kind(kind)
                .cardinality(Cardinality::Optional)
                .exclusive_group("choice".to_owned())
                .exclusive_group_required(true)
                .build()
        })
        .collect();
        let command = SelectionGroups::apply(
            Command::new("choose")
                .arg(Arg::new("flag").long("flag"))
                .arg(Arg::new("number").long("number")),
            &arguments,
        );
        command.clone().debug_assert();
        assert_eq!(
            command
                .clone()
                .try_get_matches_from(["choose"])
                .unwrap_err()
                .kind(),
            ErrorKind::MissingRequiredArgument
        );
        assert!(
            command
                .clone()
                .try_get_matches_from(["choose", "--flag", "false"])
                .is_ok()
        );
        assert!(
            command
                .clone()
                .try_get_matches_from(["choose", "--number", "0"])
                .is_ok()
        );
        assert_eq!(
            command
                .try_get_matches_from(["choose", "--flag", "false", "--number", "0"])
                .unwrap_err()
                .kind(),
            ErrorKind::ArgumentConflict
        );
    }
}
