use std::process::Stdio;

use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
    MetaObject, RequestMetaObject, RequestParamsMeta as _,
};
use rmcp::service::{RoleClient, RunningService};
use serde_json::Value;
use tokio::io::AsyncReadExt;

use super::BinaryProject;

/// Actual stdio server with an attached protocol client and separately retained diagnostics.
#[derive(bon::Builder)]
pub(crate) struct McpSession {
    pub(crate) client: RunningService<RoleClient, ClientConfig>,
    child: tokio::process::Child,
    diagnostics: tokio::task::JoinHandle<String>,
}

impl McpSession {
    /// Connected protocol client for the project's actual stdio server.
    pub(crate) async fn start(project: &BinaryProject, arguments: &[&str]) -> Self {
        let mut all = arguments.to_vec();
        all.push("mcp");
        let mut command = tokio::process::Command::from(project.command(&all));
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let diagnostics = tokio::spawn(async move {
            let mut text = String::new();
            stderr.read_to_string(&mut text).await.unwrap();
            text
        });
        let client = ClientConfig::new(
            ClientCapabilities::builder().build(),
            Implementation::from_build_env(),
        )
        .serve((stdout, stdin))
        .await
        .unwrap();
        Self::builder()
            .client(client)
            .child(child)
            .diagnostics(diagnostics)
            .build()
    }

    /// Calls the tool with the attribution (or any other member) the request states under its `_meta` key.
    pub(crate) async fn call_with_meta(
        &self,
        name: &'static str,
        arguments: Value,
        meta: Value,
    ) -> CallToolResult {
        let (Value::Object(arguments), Value::Object(meta)) = (arguments, meta) else {
            panic!("the arguments and the meta of a call are objects");
        };
        let mut params = CallToolRequestParams::new(name).with_arguments(arguments);
        params.set_meta(RequestMetaObject(MetaObject(meta)));
        self.client.call_tool(params).await.unwrap()
    }

    pub(crate) async fn call(&self, name: &'static str, arguments: Value) -> CallToolResult {
        let Value::Object(arguments) = arguments else {
            panic!("the arguments of a call are an object");
        };
        self.client
            .call_tool(CallToolRequestParams::new(name).with_arguments(arguments))
            .await
            .unwrap()
    }

    /// Closes the connection and waits for the server to end its session.
    pub(crate) async fn finish(self) {
        self.finish_with_diagnostics().await;
    }

    /// Closes the actual protocol session and retains its separately emitted diagnostics.
    pub(crate) async fn finish_with_diagnostics(mut self) -> String {
        self.client.cancel().await.unwrap();
        let status = self.child.wait().await.unwrap();
        assert!(status.success(), "the server must end cleanly: {status}");
        self.diagnostics.await.unwrap()
    }
}
