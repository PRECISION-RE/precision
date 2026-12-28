mod daemon_command;
mod discard_report_command;
mod init_command;
#[cfg(feature = "mcp")]
mod mcp_command;
mod merge_driver_command;
mod operation_command;
mod recover_files;
mod shared_project;

pub(crate) use daemon_command::DaemonCommand;
pub(crate) use discard_report_command::DiscardReportCommand;
pub(crate) use init_command::InitCommand;
#[cfg(feature = "mcp")]
pub(crate) use mcp_command::McpCommand;
pub(crate) use merge_driver_command::MergeDriverCommand;
pub(crate) use operation_command::OperationCommand;
pub(crate) use recover_files::RecoverFilesCommand;

#[cfg(test)]
mod tests {
    use clap::{Args, Command, FromArgMatches};

    use super::DaemonCommand;
    use crate::arguments::GlobalArguments;

    #[test]
    fn prior_typed_stop_precedes_server_preparation() {
        let matches = GlobalArguments::augment_args(Command::new("precision"))
            .get_matches_from(["precision"]);
        let globals = GlobalArguments::from_arg_matches(&matches).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                runtime.block_on(DaemonCommand::run(&globals, &matches)),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            #[cfg(feature = "mcp")]
            assert!(matches!(
                runtime.block_on(super::McpCommand::run(&globals, &matches)),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
