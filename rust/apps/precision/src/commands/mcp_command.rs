use clap::{ArgMatches, Command};
use precision_contract_projection::DescriptorModel;
use precision_mcp::{McpServer, McpTransport, ToolCatalog};
use precision_registry::OperationRegistry;
use precision_resource_bounds::ResourceBounds;
use rmcp::ServiceExt;

use super::shared_project::SharedProject;
use crate::arguments::{DecisionOriginArgument, GlobalArguments, Mode};
use crate::composition::Access;
use crate::constants::{MCP_CLIENT_NAME, MCP_COMMAND, VERSION};
use crate::error::ApplicationError;
use crate::output;
use crate::startup_line::StartupLine;

/// The command that serves the operations to a language model over MCP on its standard input and output.
///
/// The server uses an existing daemon when available. In automatic mode it shares a project it opens
/// with other local clients for as long as stdio stays open. Explicit direct mode keeps exclusive access.
/// Calls default to client `mcp` and a language model decision unless the command or request says otherwise.
/// Notices go to standard error because standard output carries the protocol.
#[derive(Debug, Clone, Copy)]
pub(crate) struct McpCommand;

impl McpCommand {
    /// The definition of the command.
    pub(crate) fn definition() -> Command {
        Command::new(MCP_COMMAND)
            .about("Serve the operations to a language model over MCP on standard input and output")
            .after_help("In auto mode, CLI and MCP share one project writer. Use --mode direct for exclusive access.")
    }

    /// Serves until the client closes the connection.
    pub(crate) async fn run(
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<std::ops::ControlFlow<()>, ApplicationError> {
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let attribution =
            globals.attribution_defaulting(matches, MCP_CLIENT_NAME, DecisionOriginArgument::Llm);
        if precision_project::OpenAuthority::entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let attribution = attribution?;
        let catalog = ToolCatalog::builder()
            .registry(&OperationRegistry::embedded()?)
            .model(&DescriptorModel::from_bytes(
                precision_contract::DESCRIPTOR_SET,
            )?)
            .build()?;
        let std::ops::ControlFlow::Continue(access) = Access::obtain(globals).await? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let server = McpServer::builder()
            .catalog(catalog)
            .transport(access.transport().clone())
            .defaults(attribution)
            .bounds(*globals.settings.bounds())
            .version(VERSION)
            .build();
        let outcome = Box::pin(Self::run_session(server, &access, globals, matches))
            .await
            .map(|()| std::ops::ControlFlow::Continue(()));
        access.end(outcome, globals.output).await
    }

    async fn run_session(
        server: McpServer,
        access: &Access,
        globals: &GlobalArguments,
        matches: &ArgMatches,
    ) -> Result<(), ApplicationError> {
        let shared = if globals.mode == Mode::Auto {
            SharedProject::bind(access, globals)?
        } else {
            None
        };
        output::notice(&StartupLine::of(
            MCP_COMMAND,
            &format!("serving {}", globals.project.display()),
            matches,
            &globals.settings,
        ));
        // Keep the large MCP startup future out of the nested listener and checkpoint futures.
        let protocol = Box::pin(Self::serve(server, globals.settings.bounds()));
        match shared {
            Some(local) => local.serve_stdio(protocol).await,
            None => protocol.await,
        }
    }

    async fn serve(server: McpServer, bounds: &ResourceBounds) -> Result<(), ApplicationError> {
        let running = server
            .serve(
                McpTransport::builder()
                    .read(tokio::io::stdin())
                    .write(tokio::io::stdout())
                    .bounds(bounds)
                    .build(),
            )
            .await
            .map_err(|error| ApplicationError::McpStart(Box::new(error).into()))?;
        running
            .waiting()
            .await
            .map(|_reason| ())
            .map_err(ApplicationError::McpEnd)
    }
}
