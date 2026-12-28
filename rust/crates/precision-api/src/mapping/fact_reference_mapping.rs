use super::{
    element_mapping::ElementMapping, fact_component_mapping::FactComponentMapping,
    fact_metadata_mapping::FactMetadataMapping,
};
use precision_claims::FactKey;
use precision_contract::precision::annotation::v1 as wire;

/// Shared complete fact-slot identity projection.
pub(super) struct FactReferenceMapping;

impl FactReferenceMapping {
    pub(super) fn parse(reference: &wire::FactRef) -> Result<FactKey, connectrpc::ConnectError> {
        crate::RequestValidation::check(reference)?;
        let fact = FactKey::builder()
            .element(ElementMapping::subject(&reference.subject)?)
            .kind(FactMetadataMapping::parse_kind(reference.kind)?)
            .build();
        Ok(match reference.component.as_option() {
            Some(component) => fact.with_component(FactComponentMapping::parse(component)?),
            None => fact,
        })
    }

    pub(super) fn fact(fact: FactKey) -> wire::FactRef {
        wire::FactRef {
            subject: ElementMapping::subject_reference(fact.element()).into(),
            kind: FactMetadataMapping::fact_kind(fact.kind()).into(),
            component: fact.component().map(FactComponentMapping::component).into(),
            ..wire::FactRef::default()
        }
    }
}
