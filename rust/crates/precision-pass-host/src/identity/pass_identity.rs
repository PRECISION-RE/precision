use std::fmt;

use super::pass_name::{PassName, PassNameError};
use super::pass_origin::PassOrigin;

/// The identity of a pass: its name and where it comes from.
///
/// Two passes with one name and two origins are two passes: disabling an extension's pass never disables the
/// built-in pass of the same name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassIdentity {
    origin: PassOrigin,
    name: PassName,
}

#[bon::bon]
impl PassIdentity {
    /// The identity of the pass `name` of `origin`.
    ///
    /// # Errors
    ///
    /// [`PassNameError`] when `name` is empty, too long or holds a control character.
    #[builder]
    pub fn new(origin: PassOrigin, name: &str) -> Result<Self, PassNameError> {
        Ok(Self {
            origin,
            name: PassName::new(name)?,
        })
    }

    /// The identity of the built-in pass `name`.
    ///
    /// # Errors
    ///
    /// [`PassNameError`] when `name` is empty, too long or holds a control character.
    pub fn built_in(name: &str) -> Result<Self, PassNameError> {
        Self::builder()
            .origin(PassOrigin::BuiltIn)
            .name(name)
            .build()
    }

    /// The identity of the pass `name` contributed by an extension.
    ///
    /// # Errors
    ///
    /// [`PassNameError`] when `name` is empty, too long or holds a control character.
    pub fn extension(name: &str) -> Result<Self, PassNameError> {
        Self::builder()
            .origin(PassOrigin::Extension)
            .name(name)
            .build()
    }

    /// Where the pass comes from.
    #[must_use]
    pub const fn origin(&self) -> PassOrigin {
        self.origin
    }

    /// The name of the pass.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_str()
    }
}

impl fmt::Display for PassIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} pass {}", self.origin, self.name)
    }
}
