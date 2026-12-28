use bon::Builder;

use super::load_configuration_field::LoadConfigurationField;
use super::load_configuration_value::LoadConfigurationValue;
use super::safe_seh_table::SafeSehTable;

/// The load configuration directory of an image, as far as the image declares it.
///
/// The directory carries its own size, and an image of 2005 can declare a directory shorter than the structure of
/// today. The values hold exactly the fields the declared size reaches; a field beyond it is absent, never zero.
/// Built with [`LoadConfiguration::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct LoadConfiguration {
    declared_size: u32,
    values: Vec<LoadConfigurationValue>,
    safe_seh_table: Option<SafeSehTable>,
}

impl LoadConfiguration {
    /// Size the directory declares for itself, in bytes.
    #[must_use]
    pub const fn declared_size(&self) -> u32 {
        self.declared_size
    }

    /// The fields the directory holds, in the order of the directory.
    #[must_use]
    pub fn values(&self) -> &[LoadConfigurationValue] {
        &self.values
    }

    /// The value of `field`, `None` when the directory is too short to hold the field.
    #[must_use]
    pub fn get(&self, field: LoadConfigurationField) -> Option<u32> {
        self.values
            .iter()
            .find(|value| value.field() == field)
            .map(|value| value.value())
    }

    /// The table of safe exception handlers, `None` when the directory declares none.
    #[must_use]
    pub const fn safe_seh_table(&self) -> Option<&SafeSehTable> {
        self.safe_seh_table.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::{LoadConfiguration, LoadConfigurationField, LoadConfigurationValue};

    #[test]
    fn a_field_the_directory_holds_is_found_and_one_it_lacks_is_absent() {
        let configuration = LoadConfiguration::builder()
            .declared_size(64)
            .values(vec![
                LoadConfigurationValue::builder()
                    .field(LoadConfigurationField::SecurityCookie)
                    .value(0x0079_a000)
                    .build(),
            ])
            .build();

        assert_eq!(
            configuration.get(LoadConfigurationField::SecurityCookie),
            Some(0x0079_a000)
        );
        assert_eq!(
            configuration.get(LoadConfigurationField::SeHandlerTable),
            None
        );
        assert!(configuration.safe_seh_table().is_none());
    }
}
