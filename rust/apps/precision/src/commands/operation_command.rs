use clap::ArgMatches;
use precision_api::RawCall;
use precision_attribution::AttributionRecord;
use precision_command_line::{CommandTree, Invocation, ListedPage, Listing, Presentation};

use crate::arguments::{GlobalArguments, OutputFormat};
use crate::composition::Access;
use crate::error::ApplicationError;
use crate::output;

/// A command that calls an operation of the registry.
///
/// The request goes through the handlers of the API whichever way the project is reached: in this process, when it
/// holds the project, or over the endpoint of the daemon that does. The same handlers answer the same bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OperationCommand;

impl OperationCommand {
    /// Calls the operation `name` with the arguments in `matches` and shows its answer.
    ///
    /// Listings walk every page by default. A token or `--single-page` selects one page.
    pub(crate) async fn run(
        globals: &GlobalArguments,
        tree: &CommandTree,
        name: &str,
        matches: &ArgMatches,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let invocation = tree.invocation(name, matches);
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let invocation = invocation?;
        let body = match invocation.response_budget() {
            Some(field) => {
                RawCall::with_response_budget(invocation.body(), field, globals.settings.bounds())
                    .map_err(ApplicationError::from)
            }
            None => Ok(invocation.body().to_owned()),
        };
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let body = body?;
        let who = globals.attribution();
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let who = who?;
        let std::ops::ControlFlow::Continue(access) = Access::obtain(globals).await? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let answers = Self::answers(globals, &access, &who, &invocation, &body).await;
        access.end(answers, globals.output).await
    }

    /// Writes the answer of the call, then each following page while the answer names one.
    async fn answers(
        globals: &GlobalArguments,
        access: &Access,
        who: &AttributionRecord,
        invocation: &Invocation,
        prepared_body: &str,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        let walk = invocation.paged()
            && !invocation.single_page()
            && RawCall::page_token(prepared_body).is_none();
        // A walk shows what an answer says of the whole once; one page names the token of the next.
        let mut page = ListedPage {
            header: true,
            next_token: !walk,
        };
        let mut body = prepared_body.to_owned();
        loop {
            let answer = if invocation.paged() {
                RawCall::send_paged(
                    access.transport(),
                    who,
                    invocation.path(),
                    &body,
                    globals.settings.bounds(),
                )
                .await
            } else {
                RawCall::send_bounded(
                    access.transport(),
                    who,
                    invocation.path(),
                    &body,
                    globals.settings.bounds(),
                )
                .await
            };
            if precision_project::OpenAuthority::entry()?.is_break() {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            let answer = answer?;
            let shown = Self::show(globals, invocation.command(), &answer, page);
            page.header = !walk;
            if precision_project::OpenAuthority::entry()?.is_break() {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            shown?;
            if let Some(notice) = RawCall::decision_notice(
                access.transport(),
                who,
                invocation.path(),
                &body,
                &answer,
                globals.settings.bounds(),
            )
            .await
            {
                output::notice(notice);
            }
            match RawCall::next_page_token(&answer) {
                Some(token) if walk => body = RawCall::with_page_token(&body, &token),
                _ => return Ok(std::ops::ControlFlow::Continue(())),
            }
        }
    }

    /// Writes one answer of `command` in the output format of the invocation.
    fn show(
        globals: &GlobalArguments,
        command: &str,
        answer: &str,
        page: ListedPage,
    ) -> Result<(), ApplicationError> {
        match globals.output {
            OutputFormat::Json => output::line(answer),
            OutputFormat::Hexadecimal => output::line(&Presentation::hexadecimal(answer)?),
            OutputFormat::Text => match Listing::of(command, answer, page)? {
                Some(listing) if listing.is_empty() => {}
                Some(listing) => output::line(&listing),
                None => output::line(&Presentation::hexadecimal(answer)?),
            },
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use clap::{Args, Command, FromArgMatches};

    use super::OperationCommand;
    use crate::arguments::GlobalArguments;

    #[test]
    fn prior_typed_stop_precedes_invocation_preparation() {
        let matches = GlobalArguments::augment_args(Command::new("precision"))
            .get_matches_from(["precision"]);
        let globals = GlobalArguments::from_arg_matches(&matches).unwrap();
        let descriptor = precision_contract_projection::DescriptorModel::from_bytes(
            precision_contract::DESCRIPTOR_SET,
        )
        .unwrap();
        let tree = precision_command_line::CommandTree::new(
            precision_contract_projection::CliModel::of(&descriptor).unwrap(),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let result =
                runtime.block_on(OperationCommand::run(&globals, &tree, "missing", &matches));
            assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
