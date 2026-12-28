/// A command of the command line, ready to be sent: the method it calls and the `ProtoJSON` body of its request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    command: String,
    path: String,
    body: String,
    paged: bool,
    single_page: bool,
    response_budget: Option<precision_contract_projection::ResponseBudgetField>,
}

#[bon::bon]
impl Invocation {
    /// Registry command with its Connect method path and encoded request body.
    #[builder]
    pub(crate) fn new(
        command: String,
        path: String,
        body: String,
        paged: bool,
        single_page: bool,
        response_budget: Option<precision_contract_projection::ResponseBudgetField>,
    ) -> Self {
        Self {
            command,
            path,
            body,
            paged,
            single_page,
            response_budget,
        }
    }

    /// Name of the command on the command line.
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }

    /// Path of the method in a Connect request: a slash, the service, a slash, the method.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the method pages its response, so the caller may walk its pages.
    #[must_use]
    pub const fn paged(&self) -> bool {
        self.paged
    }

    /// Whether the user requested a single page even without a continuation token.
    #[must_use]
    pub const fn single_page(&self) -> bool {
        self.single_page
    }

    /// Independent response-byte offer with its actual contract field spellings.
    #[must_use]
    pub fn response_budget(&self) -> Option<&precision_contract_projection::ResponseBudgetField> {
        self.response_budget.as_ref()
    }

    /// The request, as compact `ProtoJSON` text.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }
}
