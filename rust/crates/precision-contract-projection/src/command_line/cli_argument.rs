use bon::Builder;

use super::argument_kind::ArgumentKind;
use super::cardinality::Cardinality;

/// One argument of a command: a field of the request message of its operation.
///
/// Built with [`CliArgument::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct CliArgument {
    name: String,
    field: String,
    json_name: String,
    kind: ArgumentKind,
    cardinality: Cardinality,
    description: Option<String>,
    exclusive_group: Option<String>,
    #[builder(default)]
    exclusive_group_required: bool,
    #[builder(default)]
    message_required: bool,
    #[builder(default)]
    members: Vec<CliArgument>,
}

impl CliArgument {
    /// Name of the argument on the command line, in kebab case.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Name of the field in the `.proto` file.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// Name of the property in the `ProtoJSON` request the argument is written to.
    #[must_use]
    pub fn json_name(&self) -> &str {
        &self.json_name
    }

    /// Type of the value.
    #[must_use]
    pub const fn kind(&self) -> &ArgumentKind {
        &self.kind
    }

    /// How many values the argument takes.
    #[must_use]
    pub const fn cardinality(&self) -> &Cardinality {
        &self.cardinality
    }

    /// The comment written before the field, when it has one.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// Local oneof name; at most one field alternative may be selected within its containing message.
    #[must_use]
    pub fn exclusive_group(&self) -> Option<&str> {
        self.exclusive_group.as_deref()
    }

    /// Whether the containing message requires one alternative of this field's genuine oneof.
    #[must_use]
    pub const fn exclusive_group_required(&self) -> bool {
        self.exclusive_group_required
    }

    /// Whether this message field must be present when its containing message is present.
    ///
    /// Used to activate nested oneof requirements; other field validation remains server-enforced.
    #[must_use]
    pub const fn message_required(&self) -> bool {
        self.message_required
    }

    /// The arguments of the fields of the message this argument takes, empty for any other kind.
    ///
    /// A message nested in itself, directly or through other messages, has no members at the second level.
    #[must_use]
    pub fn members(&self) -> &[CliArgument] {
        &self.members
    }
}
