use bon::Builder;

use super::idempotency::Idempotency;
use super::operation_options::OperationOptions;

/// One method of a service of the contract with the registry metadata it declares.
///
/// Built with [`Operation::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct Operation {
    service: String,
    method: String,
    input: String,
    output: String,
    client_streaming: bool,
    server_streaming: bool,
    idempotency: Idempotency,
    options: Option<OperationOptions>,
}

impl Operation {
    /// Full name of the service.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Name of the method.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Full name of the method: the service, a dot, the method.
    #[must_use]
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.service, self.method)
    }

    /// Path of the method in a Connect or gRPC request: a slash, the service, a slash, the method.
    #[must_use]
    pub fn path(&self) -> String {
        format!("/{}/{}", self.service, self.method)
    }

    /// Full name of the request message.
    #[must_use]
    pub fn input(&self) -> &str {
        &self.input
    }

    /// Full name of the response message.
    #[must_use]
    pub fn output(&self) -> &str {
        &self.output
    }

    /// Whether the client streams its requests.
    #[must_use]
    pub const fn client_streaming(&self) -> bool {
        self.client_streaming
    }

    /// Whether the server streams its responses.
    #[must_use]
    pub const fn server_streaming(&self) -> bool {
        self.server_streaming
    }

    /// Idempotency of the method.
    #[must_use]
    pub const fn idempotency(&self) -> Idempotency {
        self.idempotency
    }

    /// Registry metadata, `None` when the method declares none.
    #[must_use]
    pub const fn options(&self) -> Option<&OperationOptions> {
        self.options.as_ref()
    }
}
