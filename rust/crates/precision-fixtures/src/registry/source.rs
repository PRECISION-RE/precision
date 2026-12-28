mod constants;

use constants::VERSION_DECLARATION;

/// The text of the registry options source of the contract, which declares the version of the contract.
///
/// The tests read the version a release assigned from here, so none of them pins the value.
#[derive(Debug, Clone)]
pub struct RegistrySource {
    text: String,
}

impl RegistrySource {
    /// The registry options source whose text is `text`.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    /// The version text when the source contains a complete quoted declaration.
    #[must_use]
    pub fn declared_version(&self) -> Option<&str> {
        let (_, rest) = self.text.split_once(VERSION_DECLARATION)?;
        rest.split_once('"').map(|(version, _)| version)
    }

    /// The source declaring `version` when its own quoted declaration is complete.
    #[must_use]
    pub fn declaring(&self, version: &str) -> Option<String> {
        Some(self.text.replace(
            &format!("{VERSION_DECLARATION}{}\"", self.declared_version()?),
            &format!("{VERSION_DECLARATION}{version}\""),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::RegistrySource;

    #[test]
    fn an_absent_version_declaration_is_returned_without_panicking() {
        let source = RegistrySource::new("syntax = \"proto3\";");
        assert_eq!(source.declared_version(), None);
        assert_eq!(source.declaring("2.0.0"), None);
    }

    #[test]
    fn an_unterminated_version_declaration_is_returned_without_panicking() {
        let source =
            RegistrySource::new("option (precision.registry.v1.contract_version) = \"1.2.3");
        assert_eq!(source.declared_version(), None);
        assert_eq!(source.declaring("2.0.0"), None);
    }

    #[test]
    fn a_complete_declaration_is_read_and_can_be_reassigned() {
        let source =
            RegistrySource::new("option (precision.registry.v1.contract_version) = \"1.2.3\";");
        assert_eq!(source.declared_version(), Some("1.2.3"));
        let reassigned = RegistrySource::new(source.declaring("2.0.0").unwrap());
        assert_eq!(reassigned.declared_version(), Some("2.0.0"));
    }
}
