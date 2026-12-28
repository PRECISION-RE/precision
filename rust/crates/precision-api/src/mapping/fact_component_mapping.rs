use precision_contract::precision::annotation::v1 as wire;

/// Shared projection of independently arbitrated fact components.
pub(super) struct FactComponentMapping;
impl FactComponentMapping {
    pub(super) fn parse(
        component: &wire::FactComponent,
    ) -> Result<precision_claims::FactComponent, connectrpc::ConnectError> {
        use super::input_validation::InputValidation;
        use precision_claims::FactComponent;
        use wire::fact_component::Component;
        Ok(
            match component
                .component
                .as_ref()
                .ok_or_else(|| InputValidation::missing("fact.component"))?
            {
                Component::Parameter(index) => FactComponent::Parameter {
                    index: precision_abi::ParameterIndex::new(*index),
                },
                Component::Return(index) => FactComponent::Return {
                    index: precision_abi::ReturnIndex::new(*index),
                },
                Component::StackCleanup(_) => FactComponent::StackCleanup {},
                Component::TypeShape(_) => FactComponent::TypeShape {},
                Component::TypeSize(_) => FactComponent::TypeSize {},
                Component::ParameterCount(_) => FactComponent::ParameterCount {},
                Component::ParameterList(_) => FactComponent::ParameterList {},
                Component::Field(field) => {
                    use precision_contract::precision::types::v1::FieldProperty as WireProperty;
                    use precision_types::FieldProperty;
                    let property = match field.property.as_known() {
                        Some(WireProperty::FIELD_PROPERTY_PRESENCE) => FieldProperty::Presence,
                        Some(WireProperty::FIELD_PROPERTY_NAME) => FieldProperty::Name,
                        Some(WireProperty::FIELD_PROPERTY_TYPE) => FieldProperty::Type,
                        Some(WireProperty::FIELD_PROPERTY_OFFSET) => FieldProperty::Offset,
                        Some(WireProperty::FIELD_PROPERTY_SIZE) => FieldProperty::Size,
                        Some(WireProperty::FIELD_PROPERTY_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("field.property"));
                        }
                    };
                    FactComponent::Field {
                        index: precision_types::FieldIndex::new(field.index),
                        property,
                    }
                }
            },
        )
    }

    pub(super) fn component(component: precision_claims::FactComponent) -> wire::FactComponent {
        use precision_contract::precision::annotation::v1::fact_component::Component;
        let component = match component {
            precision_claims::FactComponent::Parameter { index } => {
                Component::Parameter(index.get())
            }
            precision_claims::FactComponent::Return { index } => Component::Return(index.get()),
            precision_claims::FactComponent::TypeShape {} => {
                Component::from(wire::TypeShapeComponent::default())
            }
            precision_claims::FactComponent::TypeSize {} => {
                Component::from(wire::TypeSizeComponent::default())
            }
            precision_claims::FactComponent::ParameterCount {} => {
                Component::from(wire::ParameterCountComponent::default())
            }
            precision_claims::FactComponent::ParameterList {} => {
                Component::from(wire::ParameterListComponent::default())
            }
            precision_claims::FactComponent::Field { index, property } => {
                use precision_contract::precision::types::v1::{FieldComponent, FieldProperty};
                let property = match property {
                    precision_types::FieldProperty::Presence => {
                        FieldProperty::FIELD_PROPERTY_PRESENCE
                    }
                    precision_types::FieldProperty::Name => FieldProperty::FIELD_PROPERTY_NAME,
                    precision_types::FieldProperty::Type => FieldProperty::FIELD_PROPERTY_TYPE,
                    precision_types::FieldProperty::Offset => FieldProperty::FIELD_PROPERTY_OFFSET,
                    precision_types::FieldProperty::Size => FieldProperty::FIELD_PROPERTY_SIZE,
                };
                Component::from(FieldComponent {
                    index: index.get(),
                    property: property.into(),
                    ..FieldComponent::default()
                })
            }
            precision_claims::FactComponent::StackCleanup {} => {
                Component::from(wire::StackCleanupComponent::default())
            }
        };
        wire::FactComponent {
            component: Some(component),
            ..wire::FactComponent::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buffa::Message;
    use precision_claims::FactComponent;
    use precision_types::{FieldIndex, FieldProperty};
    #[test]
    fn independent_type_components_preserve_presence_through_both_codecs() {
        let components = [
            (FactComponent::TypeShape {}, "typeShape"),
            (FactComponent::TypeSize {}, "typeSize"),
            (FactComponent::ParameterCount {}, "parameterCount"),
            (FactComponent::ParameterList {}, "parameterList"),
        ];
        for (component, field) in components {
            let wire = FactComponentMapping::component(component);
            let json = serde_json::to_value(&wire).unwrap();
            assert_eq!(json, serde_json::json!({field: {}}));
            assert_eq!(
                serde_json::from_value::<wire::FactComponent>(json).unwrap(),
                wire
            );
            assert_eq!(
                wire::FactComponent::decode_from_slice(&wire.encode_to_vec()).unwrap(),
                wire
            );
        }
    }
    #[test]
    fn field_components_keep_their_property_and_full_source_index() {
        use precision_contract::precision::annotation::v1::fact_component::Component;
        for (property, expected) in [
            (FieldProperty::Presence, 1),
            (FieldProperty::Name, 2),
            (FieldProperty::Type, 3),
            (FieldProperty::Offset, 4),
            (FieldProperty::Size, 5),
        ] {
            let wire = FactComponentMapping::component(FactComponent::Field {
                index: FieldIndex::new(u32::MAX),
                property,
            });
            let Some(Component::Field(field)) = wire.component.as_ref() else {
                panic!("typed field component")
            };
            assert_eq!(field.index, u32::MAX);
            assert_eq!(field.property.to_i32(), expected);
            let json = serde_json::to_value(&wire).unwrap();
            assert_eq!(
                serde_json::from_value::<wire::FactComponent>(json).unwrap(),
                wire
            );
            assert_eq!(
                wire::FactComponent::decode_from_slice(&wire.encode_to_vec()).unwrap(),
                wire
            );
        }
    }
}
