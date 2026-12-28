use super::load_configuration_field::LoadConfigurationField;

/// The value an image gives to one field of its load configuration directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LoadConfigurationValue {
    field: LoadConfigurationField,
    value: u32,
}

#[bon::bon]
impl LoadConfigurationValue {
    /// The value `value` of `field`.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn new(field: LoadConfigurationField, value: u32) -> Self {
        Self { field, value }
    }

    /// Field the value belongs to.
    #[must_use]
    pub const fn field(self) -> LoadConfigurationField {
        self.field
    }

    /// Value of the field, zero-extended to 32 bits when the field is narrower.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.value
    }
}
