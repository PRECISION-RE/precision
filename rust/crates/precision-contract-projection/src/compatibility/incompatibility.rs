use thiserror::Error;

/// A change between two versions of the contract that can break a client, a server or a stored value built for the
/// earlier version; each names the element that changed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Incompatibility {
    /// A message is gone.
    #[error("the message {message} was removed")]
    MessageRemoved {
        /// Full name of the message.
        message: String,
    },
    /// A field is gone and its number or its name is not reserved.
    #[error(
        "the field {field} (number {number}) of {message} was removed without reserving {missing}"
    )]
    FieldRemoved {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// Number of the field.
        number: u32,
        /// What the message leaves unreserved: its number, its name, or both.
        missing: &'static str,
    },
    /// A field keeps its name and takes another number.
    #[error("the field {field} of {message} changed its number from {before} to {after}")]
    FieldRenumbered {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// Number in the earlier version.
        before: u32,
        /// Number in the later version.
        after: u32,
    },
    /// A field keeps its number and takes another name.
    #[error("the field number {number} of {message} changed its name from {before} to {after}")]
    FieldRenamed {
        /// Full name of the message.
        message: String,
        /// Number of the field.
        number: u32,
        /// Name in the earlier version.
        before: String,
        /// Name in the later version.
        after: String,
    },
    /// A field changes its type or its cardinality.
    #[error("the field {field} of {message} changed its type from {before} to {after}")]
    FieldTypeChanged {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// Type in the earlier version.
        before: String,
        /// Type in the later version.
        after: String,
    },
    /// A field changes the oneof it belongs to.
    #[error("the field {field} of {message} changed its oneof from {before:?} to {after:?}")]
    FieldOneofChanged {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// Oneof in the earlier version.
        before: Option<String>,
        /// Oneof in the later version.
        after: Option<String>,
    },
    /// A field changes whether its presence is tracked.
    #[error("the field {field} of {message} changed its presence from {before} to {after}")]
    FieldPresenceChanged {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// Presence in the earlier version.
        before: String,
        /// Presence in the later version.
        after: String,
    },
    /// A number the earlier version reserved is used again.
    #[error("{element} uses the number {number}, which the earlier version reserved, for {user}")]
    ReservedNumberReused {
        /// Full name of the message or enum.
        element: String,
        /// The number.
        number: i64,
        /// Name of the field or value that uses it.
        user: String,
    },
    /// A name the earlier version reserved is used again.
    #[error("{element} uses the name {name}, which the earlier version reserved")]
    ReservedNameReused {
        /// Full name of the message or enum.
        element: String,
        /// The name.
        name: String,
    },
    /// A reservation of the earlier version is gone.
    #[error("{element} no longer reserves {reservation}")]
    ReservationRemoved {
        /// Full name of the message or enum.
        element: String,
        /// What was reserved: a number, a range or a name.
        reservation: String,
    },
    /// An enum is gone.
    #[error("the enum {enumeration} was removed")]
    EnumRemoved {
        /// Full name of the enum.
        enumeration: String,
    },
    /// A value of an enum is gone and its number or its name is not reserved.
    #[error(
        "the value {value} (number {number}) of {enumeration} was removed without reserving {missing}"
    )]
    EnumValueRemoved {
        /// Full name of the enum.
        enumeration: String,
        /// Name of the value.
        value: String,
        /// Number of the value.
        number: i32,
        /// What the enum leaves unreserved: its number, its name, or both.
        missing: &'static str,
    },
    /// A value of an enum keeps its name and takes another number.
    #[error("the value {value} of {enumeration} changed its number from {before} to {after}")]
    EnumValueRenumbered {
        /// Full name of the enum.
        enumeration: String,
        /// Name of the value.
        value: String,
        /// Number in the earlier version.
        before: i32,
        /// Number in the later version.
        after: i32,
    },
    /// A value of an enum keeps its number and takes another name.
    #[error("the value number {number} of {enumeration} changed its name from {before} to {after}")]
    EnumValueRenamed {
        /// Full name of the enum.
        enumeration: String,
        /// Number of the value.
        number: i32,
        /// Name in the earlier version.
        before: String,
        /// Name in the later version.
        after: String,
    },
    /// A service is gone.
    #[error("the service {service} was removed")]
    ServiceRemoved {
        /// Full name of the service.
        service: String,
    },
    /// A method is gone.
    #[error("the method {method} was removed")]
    MethodRemoved {
        /// Full name of the method.
        method: String,
    },
    /// A method changes its request or response message.
    #[error("the {side} message of {method} changed from {before} to {after}")]
    MethodTypeChanged {
        /// Full name of the method.
        method: String,
        /// `request` or `response`.
        side: &'static str,
        /// Message in the earlier version.
        before: String,
        /// Message in the later version.
        after: String,
    },
    /// A method changes whether its request or response streams.
    #[error("the streaming of {method} changed")]
    MethodStreamingChanged {
        /// Full name of the method.
        method: String,
    },
    /// A method loses its registry options.
    #[error("the method {method} no longer carries registry options")]
    OperationOptionsRemoved {
        /// Full name of the method.
        method: String,
    },
    /// A field of the registry options of a method changes.
    #[error("the {option} of the method {method} changed from {before} to {after}")]
    OperationOptionChanged {
        /// Full name of the method.
        method: String,
        /// Name of the option.
        option: &'static str,
        /// Value in the earlier version.
        before: String,
        /// Value in the later version.
        after: String,
    },
    /// A validation rule is tightened: a client valid under the earlier version can be refused.
    #[error(
        "the rule {rule} of the field {field} of {message} was tightened from {before} to {after}"
    )]
    ValidationRuleTightened {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
        /// The rule, with its scope and family.
        rule: String,
        /// Value in the earlier version, `none` when the rule is new.
        before: String,
        /// Value in the later version.
        after: String,
    },
}
