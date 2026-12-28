use std::path::Path;

use serde::Deserialize;

use super::binding_kind::BindingKind;
use super::error::BindingsRegisterError;
use super::registered_binding::RegisteredBinding;

/// Register of the crates that bind an operating-system or foreign interface.
///
/// A workspace member may declare a registered crate as a direct dependency only when the entry
/// lists the member. Use through third-party crates is outside the register: tokio or interprocess
/// reaching windows-sys does not make windows-sys a dependency of the member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingsRegister {
    bindings: Vec<RegisteredBinding>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterFile {
    #[serde(default)]
    binding: Vec<RegisteredBinding>,
}

impl BindingsRegister {
    /// Register read from the file at `path`.
    ///
    /// # Errors
    ///
    /// [`BindingsRegisterError`] when the file cannot be read or is invalid.
    pub fn read(path: &Path) -> Result<Self, BindingsRegisterError> {
        let text = std::fs::read_to_string(path).map_err(|source| BindingsRegisterError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// Register parsed from `text`, the content of the file at `path`.
    ///
    /// # Errors
    ///
    /// [`BindingsRegisterError::Malformed`] when `text` is not a register,
    /// [`BindingsRegisterError::DuplicateEntry`] when a crate is registered twice,
    /// [`BindingsRegisterError::EmptyReason`] when an entry gives no reason,
    /// [`BindingsRegisterError::MissingReplacement`] when a binding user names no replacement.
    pub fn parse(text: &str, path: &Path) -> Result<Self, BindingsRegisterError> {
        let file: RegisterFile =
            toml::from_str(text).map_err(|source| BindingsRegisterError::Malformed {
                path: path.to_owned(),
                source,
            })?;
        for (index, binding) in file.binding.iter().enumerate() {
            let crate_name = binding.crate_name.clone();
            if file
                .binding
                .iter()
                .take(index)
                .any(|earlier| earlier.crate_name == crate_name)
            {
                return Err(BindingsRegisterError::DuplicateEntry { crate_name });
            }
            if binding.reason.trim().is_empty() {
                return Err(BindingsRegisterError::EmptyReason { crate_name });
            }
            let replacement_missing = binding
                .replacement
                .as_ref()
                .is_none_or(|replacement| replacement.trim().is_empty());
            if binding.kind == BindingKind::BindingUser && replacement_missing {
                return Err(BindingsRegisterError::MissingReplacement { crate_name });
            }
        }
        Ok(Self {
            bindings: file.binding,
        })
    }

    /// Registered crates in file order.
    #[must_use]
    pub fn bindings(&self) -> &[RegisteredBinding] {
        &self.bindings
    }

    /// Entry of the crate named `crate_name`.
    #[must_use]
    pub fn entry(&self, crate_name: &str) -> Option<&RegisteredBinding> {
        self.bindings
            .iter()
            .find(|binding| binding.crate_name == crate_name)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{BindingsRegister, BindingsRegisterError};
    use crate::bindings::BindingKind;

    const REGISTER: &str = r#"
[[binding]]
crate = "windows-sys"
kind = "operating-system-interface"
reason = "Win32 declarations"

[[binding]]
crate = "interprocess"
kind = "binding-user"
reason = "serves the local endpoint through named pipes"
replacement = "a pure-Rust endpoint with security descriptors"
dependents = ["precision-transport"]
"#;

    fn parse(text: &str) -> Result<BindingsRegister, BindingsRegisterError> {
        BindingsRegister::parse(text, Path::new("bindings-register.toml"))
    }

    #[test]
    fn the_entries_are_read_with_their_kind_and_dependents() {
        let register = parse(REGISTER).unwrap();
        assert_eq!(register.bindings().len(), 2);
        let interface = register.entry("windows-sys").unwrap();
        assert_eq!(interface.kind, BindingKind::OperatingSystemInterface);
        assert_eq!(interface.dependents, Vec::<String>::new());
        let user = register.entry("interprocess").unwrap();
        assert_eq!(user.kind, BindingKind::BindingUser);
        assert!(user.allows("precision-transport"));
        assert!(!user.allows("precision-attribution"));
    }

    #[test]
    fn a_binding_user_without_a_replacement_is_refused() {
        let text = REGISTER.replace(
            "replacement = \"a pure-Rust endpoint with security descriptors\"\n",
            "",
        );
        assert!(matches!(
            parse(&text),
            Err(BindingsRegisterError::MissingReplacement { crate_name }) if crate_name == "interprocess"
        ));
    }

    #[test]
    fn an_interface_entry_needs_no_replacement() {
        assert!(parse(REGISTER).is_ok());
    }

    #[test]
    fn a_crate_registered_twice_is_refused() {
        let text = format!("{REGISTER}{REGISTER}");
        assert!(matches!(
            parse(&text),
            Err(BindingsRegisterError::DuplicateEntry { .. })
        ));
    }

    #[test]
    fn an_entry_without_a_reason_is_refused() {
        let text = REGISTER.replace("Win32 declarations", "  ");
        assert!(matches!(
            parse(&text),
            Err(BindingsRegisterError::EmptyReason { .. })
        ));
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let text = REGISTER.replace("operating-system-interface", "other");
        assert!(matches!(
            parse(&text),
            Err(BindingsRegisterError::Malformed { .. })
        ));
    }

    #[test]
    fn a_missing_file_is_reported_with_its_path() {
        let error =
            BindingsRegister::read(Path::new("no-such-directory/register.toml")).unwrap_err();
        assert!(matches!(error, BindingsRegisterError::Read { .. }));
    }
}
