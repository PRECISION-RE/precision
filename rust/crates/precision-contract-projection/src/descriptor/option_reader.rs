use std::sync::Arc;

use buffa::MessageName;
use buffa_descriptor::reflect::{DynamicMessage, ReflectMessage, ValueRef};
use buffa_descriptor::{DescriptorPool, FieldDescriptor, FieldKind, SingularKind};

use super::error::DescriptorError;
use super::option_value_kind::OptionValueKind;

/// Typed reads of the fields of a dynamic message, by field name.
#[derive(Debug)]
pub(crate) struct OptionReader<'a> {
    message: &'a DynamicMessage,
}

impl<'a> OptionReader<'a> {
    pub(crate) const fn new(message: &'a DynamicMessage) -> Self {
        Self { message }
    }

    /// The custom option `extension` of the options message `options`, when it is set.
    ///
    /// Generated option messages retain custom fields for descriptor-based admission.
    /// Custom options are admitted against the pool's extension descriptors.
    pub(crate) fn extension_of<O>(
        pool: &Arc<DescriptorPool>,
        options: &O,
        extension: &str,
        element: &str,
    ) -> Result<Option<DynamicMessage>, DescriptorError>
    where
        O: buffa::Message + MessageName,
    {
        let Some(extension) = pool.extension_by_name(extension) else {
            return Ok(None);
        };
        let dynamic = DynamicMessage::from_options(Arc::clone(pool), options).ok_or_else(|| {
            DescriptorError::OptionsUndecodable {
                element: element.to_owned(),
            }
        })?;
        match dynamic.field_by_number(extension.field().number()) {
            Some(buffa_descriptor::reflect::Value::Message(message)) => Ok(Some(message.clone())),
            _ => Ok(None),
        }
    }

    /// The number of the custom enum option `extension` of the options message `options`, when it is set.
    pub(crate) fn enum_extension_of<O>(
        pool: &Arc<DescriptorPool>,
        options: &O,
        extension: &str,
        element: &str,
    ) -> Result<Option<i32>, DescriptorError>
    where
        O: buffa::Message + MessageName,
    {
        let Some(extension) = pool.extension_by_name(extension) else {
            return Ok(None);
        };
        let dynamic = DynamicMessage::from_options(Arc::clone(pool), options).ok_or_else(|| {
            DescriptorError::OptionsUndecodable {
                element: element.to_owned(),
            }
        })?;
        match dynamic.field_by_number(extension.field().number()) {
            Some(buffa_descriptor::reflect::Value::EnumNumber(number)) => Ok(Some(*number)),
            _ => Ok(None),
        }
    }

    /// Whether the custom bool option `extension` of the options message `options` is set.
    pub(crate) fn bool_extension_of<O>(
        pool: &Arc<DescriptorPool>,
        options: &O,
        extension: &str,
        element: &str,
    ) -> Result<bool, DescriptorError>
    where
        O: buffa::Message + MessageName,
    {
        let Some(extension) = pool.extension_by_name(extension) else {
            return Ok(false);
        };
        let dynamic = DynamicMessage::from_options(Arc::clone(pool), options).ok_or_else(|| {
            DescriptorError::OptionsUndecodable {
                element: element.to_owned(),
            }
        })?;
        Ok(matches!(
            dynamic.field_by_number(extension.field().number()),
            Some(buffa_descriptor::reflect::Value::Bool(true))
        ))
    }

    /// The text of the string field `field`, empty when it is unset.
    pub(crate) fn text(&self, field: &str) -> Result<String, DescriptorError> {
        match self.get(field)? {
            ValueRef::String(text) => Ok(text.to_owned()),
            value => Err(self.unexpected_value(field, OptionValueKind::String, &value)),
        }
    }

    /// The value of the bool field `field`, false when it is unset.
    pub(crate) fn flag(&self, field: &str) -> Result<bool, DescriptorError> {
        match self.get(field)? {
            ValueRef::Bool(value) => Ok(value),
            value => Err(self.unexpected_value(field, OptionValueKind::Bool, &value)),
        }
    }

    /// The name of the value of the enum field `field`; the zero value when it is unset.
    pub(crate) fn enum_value_name(&self, field: &str) -> Result<String, DescriptorError> {
        let descriptor = self.descriptor(field)?;
        let FieldKind::Singular(SingularKind::Enum(index)) = descriptor.kind() else {
            return Err(DescriptorError::NonEnumField {
                message: self.message_name().to_owned(),
                field: field.to_owned(),
                actual: descriptor.kind(),
            });
        };
        let value = self.message.get(descriptor);
        let ValueRef::EnumNumber(number) = value else {
            return Err(self.unexpected_value(field, OptionValueKind::EnumNumber, &value));
        };
        let pool = self.message.pool();
        let enumeration = pool.enumeration(index);
        enumeration
            .value(number)
            .map(|value| value.name().to_owned())
            .ok_or_else(|| DescriptorError::UnknownEnumNumber {
                enum_name: enumeration.full_name().to_owned(),
                number,
            })
    }

    fn get(&self, field: &str) -> Result<ValueRef<'a>, DescriptorError> {
        Ok(self.message.get(self.descriptor(field)?))
    }

    fn descriptor(&self, field: &str) -> Result<&FieldDescriptor, DescriptorError> {
        let pool = self.message.pool();
        pool.message(self.message.message_index())
            .field_by_name(field)
            .ok_or_else(|| DescriptorError::MissingField {
                message: self.message_name().to_owned(),
                field: field.to_owned(),
            })
    }

    fn unexpected_value(
        &self,
        field: &str,
        expected: OptionValueKind,
        value: &ValueRef<'_>,
    ) -> DescriptorError {
        DescriptorError::UnexpectedValueKind {
            message: self.message_name().to_owned(),
            field: field.to_owned(),
            expected,
            actual: OptionValueKind::from(value),
        }
    }

    fn message_name(&self) -> &str {
        self.message
            .pool()
            .message(self.message.message_index())
            .full_name()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::Arc;

    use buffa_descriptor::reflect::{DynamicMessage, ReflectMessageMut, Value};
    use buffa_descriptor::{DescriptorPool, FieldKind, ScalarType, SingularKind};

    use super::OptionReader;
    use crate::{
        CliModelError, DescriptorError, OptionValueKind, SchemaError, SourceInfo, SourceSet,
    };

    fn options() -> DynamicMessage {
        let compiled = SourceSet::new()
            .with_virtual_file(
                "options.proto",
                r#"syntax = "proto3";
package fixture;
enum Mode { NONE = 0; ENABLED = 1; }
message Options {
  string label = 1;
  bool enabled = 2;
  Mode mode = 3;
}
"#,
            )
            .compile(&["options.proto"], SourceInfo::Drop)
            .unwrap();
        let pool = Arc::new(DescriptorPool::decode(compiled.bytes()).unwrap());
        DynamicMessage::new_by_name(pool, "fixture.Options").unwrap()
    }

    #[test]
    fn absent_fields_and_incompatible_value_kinds_are_distinct() {
        let message = options();
        let reader = OptionReader::new(&message);
        assert!(matches!(
            reader.text("absent"),
            Err(DescriptorError::MissingField { message, field })
                if message == "fixture.Options" && field == "absent"
        ));
        assert!(matches!(
            reader.text("enabled"),
            Err(DescriptorError::UnexpectedValueKind {
                message, field, expected: OptionValueKind::String, actual: OptionValueKind::Bool,
            }) if message == "fixture.Options" && field == "enabled"
        ));
        assert!(matches!(
            reader.flag("label"),
            Err(DescriptorError::UnexpectedValueKind {
                expected: OptionValueKind::Bool,
                actual: OptionValueKind::String,
                ..
            })
        ));
    }

    #[test]
    fn non_enum_descriptors_are_refused_without_discarding_the_kind() {
        let message = options();
        let reader = OptionReader::new(&message);
        assert!(matches!(
            reader.enum_value_name("enabled"),
            Err(DescriptorError::NonEnumField {
                message, field, actual: FieldKind::Singular(SingularKind::Scalar(ScalarType::Bool)),
            }) if message == "fixture.Options" && field == "enabled"
        ));
    }

    #[test]
    fn unset_and_present_options_keep_their_declared_values() {
        let mut message = options();
        let reader = OptionReader::new(&message);
        assert_eq!(reader.text("label").unwrap(), "");
        assert!(!reader.flag("enabled").unwrap());
        assert_eq!(reader.enum_value_name("mode").unwrap(), "NONE");
        let pool = Arc::clone(message.pool());
        let descriptor = pool.message(message.message_index());
        message
            .try_set(
                descriptor.field_by_name("label").unwrap(),
                Value::String("named".into()),
            )
            .unwrap();
        message
            .try_set(
                descriptor.field_by_name("enabled").unwrap(),
                Value::Bool(true),
            )
            .unwrap();
        message
            .try_set(
                descriptor.field_by_name("mode").unwrap(),
                Value::EnumNumber(1),
            )
            .unwrap();
        let reader = OptionReader::new(&message);
        assert_eq!(reader.text("label").unwrap(), "named");
        assert!(reader.flag("enabled").unwrap());
        assert_eq!(reader.enum_value_name("mode").unwrap(), "ENABLED");
    }

    #[test]
    fn unknown_enum_numbers_survive_schema_and_cli_source_walks() {
        let mut message = options();
        let pool = Arc::clone(message.pool());
        let descriptor = pool
            .message(message.message_index())
            .field_by_name("mode")
            .unwrap();
        message.try_set(descriptor, Value::EnumNumber(91)).unwrap();
        let failure = OptionReader::new(&message)
            .enum_value_name("mode")
            .unwrap_err();
        assert!(matches!(
            &failure, DescriptorError::UnknownEnumNumber { enum_name, number: 91 }
                if enum_name == "fixture.Mode"
        ));
        let diagnostic = failure.to_string();
        let schema = SchemaError::from(failure);
        let cli = CliModelError::from(schema);
        assert_eq!(cli.to_string(), diagnostic);
        let schema = cli.source().unwrap().downcast_ref::<SchemaError>().unwrap();
        let descriptor = schema
            .source()
            .unwrap()
            .downcast_ref::<DescriptorError>()
            .unwrap();
        assert!(matches!(
            descriptor,
            DescriptorError::UnknownEnumNumber { number: 91, .. }
        ));
        assert!(descriptor.source().is_none());
    }

    #[test]
    fn cli_descriptor_wrapping_preserves_the_immediate_and_deeper_causes() {
        let failure = DescriptorError::ContractVersion {
            text: "invalid".to_owned(),
            source: "invalid".parse::<semver::Version>().unwrap_err(),
        };
        let cli = CliModelError::from(failure);
        let descriptor = cli
            .source()
            .unwrap()
            .downcast_ref::<DescriptorError>()
            .unwrap();
        assert!(
            descriptor
                .source()
                .unwrap()
                .downcast_ref::<semver::Error>()
                .is_some()
        );
    }
}
