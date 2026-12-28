use clap::ValueEnum;

/// How a command reaches the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Mode {
    /// Use the current owner or open the project here. MCP shares a project it opens with other clients.
    Auto,
    /// Open the project for writing in this process, and fail when another process holds it.
    Direct,
    /// Never open the project: send the command to the daemon that holds it.
    Client,
}
