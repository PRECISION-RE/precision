use thiserror::Error;

use super::super::bounded_kind::BoundedKind;
use crate::descriptor::Idempotency;
use crate::rules::RuleScope;

/// A way a contract breaks a guardrail; each names the element that breaks it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GuardrailViolation {
    /// Imports between distinct packages form a cycle.
    #[error("the packages {packages:?} form an import cycle")]
    PackageImportCycle {
        /// Sorted names of every package in the cyclic component.
        packages: Vec<String>,
    },
    /// The contract declares no version.
    #[error("the contract declares no version in its registry file")]
    ContractVersionNotDeclared,
    /// A method carries no registry options.
    #[error("the method {method} carries no registry options")]
    MethodWithoutOptions {
        /// Full name of the method.
        method: String,
    },
    /// A method leaves a field of its registry options undeclared.
    #[error("the method {method} does not declare {option} in its registry options")]
    OptionNotDeclared {
        /// Full name of the method.
        method: String,
        /// Name of the option left out.
        option: &'static str,
    },
    /// The command line name of a method is not in kebab case.
    #[error("the command line name {name:?} of the method {method} is not in kebab case")]
    CliNameNotKebabCase {
        /// Full name of the method.
        method: String,
        /// The name declared.
        name: String,
    },
    /// Two methods declare the same command line name.
    #[error("the methods {methods:?} declare the same command line name {name:?}")]
    CliNameShared {
        /// The shared name.
        name: String,
        /// Full names of the methods.
        methods: Vec<String>,
    },
    /// A method of the read class is not declared free of side effects.
    #[error(
        "the method {method} has the read effect and declares the idempotency {idempotency}, not no-side-effects"
    )]
    ReadWithSideEffects {
        /// Full name of the method.
        method: String,
        /// Idempotency the method declares.
        idempotency: Idempotency,
    },
    /// A string or bytes field of a request carries no bound on its length.
    #[error(
        "the {kind} field {field} of the request message {message} has no bound on its length in the {scope} scope"
    )]
    UnboundedRequestField {
        /// Full name of the request message.
        message: String,
        /// Name of the field.
        field: String,
        /// Whether the field holds a string or bytes.
        kind: BoundedKind,
        /// Where the bound is missing.
        scope: RuleScope,
    },
    /// A string or bytes field an answer or a refusal can carry declares no origin of its text.
    #[error("the field {field} of the message {message} does not declare the origin of its text")]
    TextOriginNotDeclared {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
    },
    /// A field that holds no text declares the origin of one.
    #[error(
        "the field {field} of the message {message} declares the origin of a text and holds none"
    )]
    TextOriginOnNonText {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
    },
    /// A map declares a text the product did not write and has text keys, which no surface can mark.
    #[error("the map field {field} of the message {message} has text keys, which cannot be marked")]
    UnmarkedMapKeys {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
    },
    /// A field is declared the product's, a request can carry it, and no pattern or closed list fixes its text.
    #[error(
        "the field {field} of the message {message} is declared the product's, and a request can write any text in it"
    )]
    ProductTextFromRequest {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
    },
    /// A validation rule has no projection status in the catalog.
    #[error("the rule {rule} of the field {field} of {message} has no projection status")]
    RuleWithoutStatus {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// The rule, as `group.rule`.
        rule: String,
    },
}
