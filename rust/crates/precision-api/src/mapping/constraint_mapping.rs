use super::ElementMapping;
use precision_claims::{BoundarySupport, ConstraintViolation};
use precision_contract::precision::annotation::v1::{self as wire, constraint_violation};

/// Projection of cross-fact consistency evidence.
pub(crate) struct ConstraintMapping;

impl ConstraintMapping {
    pub(crate) fn constraint(constraint: &ConstraintViolation) -> wire::ConstraintViolation {
        let evidence = match constraint {
            ConstraintViolation::PrototypeLayout { issues, properties } => {
                constraint_violation::Evidence::from(wire::PrototypeLayout {
                    issues: issues.iter().map(Self::prototype_issue).collect(),
                    properties: properties.iter().map(Self::prototype_property).collect(),
                    ..wire::PrototypeLayout::default()
                })
            }
            ConstraintViolation::DataLayout { issues, properties } => {
                constraint_violation::Evidence::from(wire::DataLayout {
                    issues: issues.iter().map(Self::layout_issue).collect(),
                    properties: properties.iter().map(Self::type_property).collect(),
                    ..wire::DataLayout::default()
                })
            }
            ConstraintViolation::DataTypeEvidence {
                declarations,
                evidence,
                comparisons,
                definitions,
                integers,
            } => constraint_violation::Evidence::from(wire::DataTypeEvidence {
                declarations: declarations
                    .iter()
                    .map(super::type_mapping::TypeMapping::data_support)
                    .collect(),
                evidence: evidence
                    .iter()
                    .map(super::type_mapping::TypeMapping::data_support)
                    .collect(),
                comparisons: comparisons
                    .iter()
                    .map(super::type_mapping::TypeMapping::comparison)
                    .collect(),
                definitions: definitions.iter().map(Self::type_definition).collect(),
                integers: integers
                    .iter()
                    .map(super::type_mapping::TypeMapping::integer_check)
                    .collect(),
                ..wire::DataTypeEvidence::default()
            }),
            ConstraintViolation::PrototypeEvidence {
                declarations,
                evidence,
                comparisons,
                definitions,
            } => constraint_violation::Evidence::from(wire::PrototypeEvidence {
                declarations: declarations
                    .iter()
                    .map(super::type_mapping::TypeMapping::prototype_support)
                    .collect(),
                evidence: evidence
                    .iter()
                    .map(super::type_mapping::TypeMapping::prototype_support)
                    .collect(),
                comparisons: comparisons
                    .iter()
                    .map(super::type_mapping::TypeMapping::comparison)
                    .collect(),
                definitions: definitions.iter().map(Self::type_definition).collect(),
                ..wire::PrototypeEvidence::default()
            }),
            ConstraintViolation::CallingConventionProof { effective, proofs } => {
                constraint_violation::Evidence::from(wire::CallingConventionProof {
                    effective: effective
                        .iter()
                        .map(super::abi_mapping::AbiMapping::support)
                        .collect(),
                    proofs: proofs
                        .iter()
                        .map(super::abi_mapping::AbiMapping::support)
                        .collect(),
                    ..wire::CallingConventionProof::default()
                })
            }
            ConstraintViolation::FunctionOverlap { functions } => {
                constraint_violation::Evidence::from(wire::FunctionOverlap {
                    functions: functions.iter().map(Self::support).collect(),
                    ..wire::FunctionOverlap::default()
                })
            }
        };
        wire::ConstraintViolation {
            evidence: Some(evidence),
            ..wire::ConstraintViolation::default()
        }
    }

    fn type_property(
        property: &precision_claims::TypePropertySupport,
    ) -> wire::TypePropertySupport {
        wire::TypePropertySupport {
            component: property
                .fact()
                .component()
                .map(super::fact_component_mapping::FactComponentMapping::component)
                .into(),
            support: super::type_mapping::TypeMapping::data_support(property.support()).into(),
            ..wire::TypePropertySupport::default()
        }
    }
    fn prototype_property(
        property: &precision_claims::PrototypePropertySupport,
    ) -> wire::PrototypePropertySupport {
        wire::PrototypePropertySupport {
            component: property
                .fact()
                .component()
                .map(super::fact_component_mapping::FactComponentMapping::component)
                .into(),
            support: super::type_mapping::TypeMapping::prototype_support(property.support()).into(),
            ..wire::PrototypePropertySupport::default()
        }
    }
    fn prototype_issue(
        issue: &precision_claims::PrototypeLayoutIssue,
    ) -> wire::PrototypeLayoutIssue {
        let issue = match issue {
            precision_claims::PrototypeLayoutIssue::ParameterOutsideCount { index, count } => {
                wire::prototype_layout_issue::Issue::from(wire::ParameterOutsideCount {
                    index: index.get(),
                    count: count.get(),
                    ..wire::ParameterOutsideCount::default()
                })
            }
        };
        wire::PrototypeLayoutIssue {
            issue: Some(issue),
            ..wire::PrototypeLayoutIssue::default()
        }
    }
    fn type_definition(
        property: &precision_claims::TypePropertySupport,
    ) -> wire::TypeDefinitionProperty {
        wire::TypeDefinitionProperty {
            subject: property
                .fact()
                .element()
                .type_id()
                .map(ElementMapping::type_identity)
                .into(),
            property: Self::type_property(property).into(),
            ..wire::TypeDefinitionProperty::default()
        }
    }
    fn layout_issue(issue: &precision_claims::DataLayoutIssue) -> wire::DataLayoutIssue {
        use precision_claims::DataLayoutIssue;
        use wire::data_layout_issue::Issue;
        let issue = match issue {
            DataLayoutIssue::FieldExtentOverflow {
                field,
                offset,
                size,
            } => Issue::from(wire::FieldExtentOverflow {
                field: field.get(),
                offset: offset.get(),
                size: size.get(),
                ..wire::FieldExtentOverflow::default()
            }),
            DataLayoutIssue::FieldOutsideType { field, end, size } => {
                Issue::from(wire::FieldOutsideType {
                    field: field.get(),
                    end: end.get(),
                    size: size.get(),
                    ..wire::FieldOutsideType::default()
                })
            }
            DataLayoutIssue::OverlappingFields { fields } => Issue::from(wire::OverlappingFields {
                fields: fields.iter().map(|field| field.get()).collect(),
                ..wire::OverlappingFields::default()
            }),
        };
        wire::DataLayoutIssue {
            issue: Some(issue),
            ..wire::DataLayoutIssue::default()
        }
    }

    fn support(function: &BoundarySupport) -> wire::BoundarySupport {
        wire::BoundarySupport {
            element: ElementMapping::reference(&function.fact().element()).into(),
            ranges: function
                .support()
                .value()
                .ranges()
                .map(|range| wire::FunctionBodyRange {
                    start: range.start().get(),
                    length: range.length(),
                    ..wire::FunctionBodyRange::default()
                })
                .collect(),
            claims: function
                .support()
                .claims()
                .iter()
                .map(ToString::to_string)
                .collect(),
            ..wire::BoundarySupport::default()
        }
    }
}
