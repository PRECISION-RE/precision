use precision_contract_projection::{Cardinality, CliArgument};

/// An argument that takes a value of its own: a field that is not a message with members of its own.
///
/// A message argument is not one; its fields are, each named after the whole path to it, so the `input` field of
/// the `element` of a request is `--element-input`.
#[derive(Debug, Clone)]
pub(crate) struct LeafArgument<'a> {
    id: String,
    argument: &'a CliArgument,
}

impl<'a> LeafArgument<'a> {
    /// The leaves under `arguments`, the path to them starting with `prefix`.
    pub(crate) fn of(arguments: &'a [CliArgument], prefix: &str) -> Vec<Self> {
        let mut leaves = Vec::new();
        for argument in arguments {
            let id = format!("{prefix}{}", argument.name());
            if Self::expands(argument) {
                leaves.extend(Self::of(argument.members(), &format!("{id}-")));
            } else {
                leaves.push(Self { id, argument });
            }
        }
        leaves
    }

    /// Whether the argument is a message whose fields are the arguments.
    pub(crate) fn expands(argument: &CliArgument) -> bool {
        !argument.members().is_empty()
            && matches!(
                argument.cardinality(),
                Cardinality::Single | Cardinality::Optional
            )
    }

    /// The name of the argument on the command line, without the dashes.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The argument of the model.
    pub(crate) const fn argument(&self) -> &'a CliArgument {
        self.argument
    }
}
