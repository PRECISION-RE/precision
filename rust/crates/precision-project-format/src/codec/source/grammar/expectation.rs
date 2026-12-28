/// Next grammatical input accepted by the current container state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
    /// A complete JSON value.
    Value,
    /// An array element or its closing delimiter.
    ValueOrArrayEnd,
    /// A member name or the object's closing delimiter.
    KeyOrObjectEnd,
    /// A member name after a comma.
    Key,
    /// A colon after the member name.
    Colon,
    /// A comma or array closing delimiter.
    CommaOrArrayEnd,
    /// A comma or object closing delimiter.
    CommaOrObjectEnd,
    /// Only trailing JSON whitespace.
    End,
}
