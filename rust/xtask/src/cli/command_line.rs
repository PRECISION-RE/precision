use std::path::{Path, PathBuf};

use clap::Parser;

use super::gate_command::GateCommand;

/// The repository root containing `rust/xtask`.
fn default_workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Command line of the task runner.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(name = "xtask", version, about = "Workspace gates of Precision")]
pub struct CommandLine {
    /// Diagnostic severity emitted by the task runner.
    #[arg(long, global = true, env = "XTASK_LOG_LEVEL", default_value_t = tracing::Level::INFO)]
    pub log_level: tracing::Level,
    /// Root directory of the Cargo workspace the gates inspect.
    #[arg(
        long,
        global = true,
        env = "XTASK_WORKSPACE_ROOT",
        default_value_os_t = default_workspace_root()
    )]
    pub workspace_root: PathBuf,
    /// Gate to execute.
    #[command(subcommand)]
    pub command: GateCommand,
}

#[cfg(test)]
mod tests {
    use clap::{Command, CommandFactory, Parser};

    use super::{CommandLine, GateCommand};

    fn every_argument(command: &Command) -> Vec<&clap::Arg> {
        let own = command
            .get_arguments()
            .filter(|argument| !matches!(argument.get_id().as_str(), "help" | "version"));
        let nested = command.get_subcommands().flat_map(every_argument);
        own.chain(nested).collect()
    }

    #[test]
    fn the_command_definition_is_consistent() {
        CommandLine::command().debug_assert();
    }

    #[test]
    fn every_argument_declares_its_environment_variant_under_the_task_runner_prefix() {
        let command = CommandLine::command();
        let arguments = every_argument(&command);
        assert!(arguments.len() > 1);
        for argument in arguments {
            let variable = argument.get_env().and_then(|name| name.to_str());
            assert!(
                variable.is_some_and(|name| name.starts_with("XTASK_")),
                "{} has no XTASK_ environment variant",
                argument.get_id()
            );
        }
    }

    #[test]
    fn the_purity_gate_is_selected_by_its_name() {
        let parsed = CommandLine::try_parse_from(["xtask", "purity"]).unwrap();
        assert_eq!(parsed.command, GateCommand::Purity);
    }

    #[test]
    fn the_freshness_gate_refreshes_the_index_unless_told_not_to() {
        let default = CommandLine::try_parse_from(["xtask", "deps-fresh"]).unwrap();
        let GateCommand::DepsFresh(arguments) = default.command else {
            panic!("deps-fresh must select the freshness gate");
        };
        assert!(!arguments.no_refresh);
        let skipped = CommandLine::try_parse_from(["xtask", "deps-fresh", "--no-refresh"]).unwrap();
        let GateCommand::DepsFresh(arguments) = skipped.command else {
            panic!("deps-fresh must select the freshness gate");
        };
        assert!(arguments.no_refresh);
    }

    #[test]
    fn the_compatibility_gate_tolerates_a_missing_baseline_unless_told_otherwise() {
        let default = CommandLine::try_parse_from(["xtask", "contract-compatibility"]).unwrap();
        let GateCommand::ContractCompatibility(arguments) = default.command else {
            panic!("contract-compatibility must select the compatibility gate");
        };
        assert!(!arguments.require_baseline);
        let strict =
            CommandLine::try_parse_from(["xtask", "contract-compatibility", "--require-baseline"])
                .unwrap();
        let GateCommand::ContractCompatibility(arguments) = strict.command else {
            panic!("contract-compatibility must select the compatibility gate");
        };
        assert!(arguments.require_baseline);
    }

    #[test]
    fn the_baseline_command_refuses_a_breaking_contract_unless_told_otherwise() {
        let default = CommandLine::try_parse_from(["xtask", "contract-baseline"]).unwrap();
        let GateCommand::ContractBaseline(arguments) = default.command else {
            panic!("contract-baseline must select the baseline command");
        };
        assert!(!arguments.allow_incompatible);
        let allowed =
            CommandLine::try_parse_from(["xtask", "contract-baseline", "--allow-incompatible"])
                .unwrap();
        let GateCommand::ContractBaseline(arguments) = allowed.command else {
            panic!("contract-baseline must select the baseline command");
        };
        assert!(arguments.allow_incompatible);
    }

    #[test]
    fn the_workspace_root_defaults_to_the_repository_containing_the_task_runner() {
        let parsed = CommandLine::try_parse_from(["xtask", "bindings-register"]).unwrap();
        let root = parsed.workspace_root;
        assert!(root.join("Cargo.toml").is_file());
        assert!(root.join("rust/xtask/Cargo.toml").is_file());
        assert!(root.join("proto").is_dir());
    }

    #[test]
    fn the_workspace_root_can_be_given_after_the_gate() {
        let parsed =
            CommandLine::try_parse_from(["xtask", "purity", "--workspace-root", "elsewhere"])
                .unwrap();
        assert_eq!(parsed.workspace_root, std::path::PathBuf::from("elsewhere"));
    }
}
