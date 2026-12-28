use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::element::Element;
use super::fact_component::FactComponent;
use super::fact_kind::FactKind;

/// One fact slot: a kind of fact about an element, which claims compete for.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = FactKeyView)]
#[wire_source(error = FactKeySourceError, constructed, buffered_error = FactKeyBufferedSourceError)]
pub struct FactKey {
    element: Element,
    kind: FactKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    component: Option<FactComponent>,
}

#[bon::bon]
impl FactKey {
    /// Slot of `kind` facts about `element`.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn new(element: Element, kind: FactKind) -> Self {
        Self {
            element,
            kind,
            component: None,
        }
    }

    /// Restrict this slot to one independently arbitrated component.
    #[must_use]
    pub const fn with_component(self, component: FactComponent) -> Self {
        Self {
            component: Some(component),
            ..self
        }
    }

    /// Component within the element, absent for the whole-element slot.
    #[must_use]
    pub const fn component(&self) -> Option<FactComponent> {
        self.component
    }

    /// Element the facts are about.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }

    /// Kind of the facts.
    #[must_use]
    pub const fn kind(&self) -> FactKind {
        self.kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_abi::ParameterIndex;
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
    #[test]
    fn unscoped_bytes_are_preserved_and_components_are_distinct_slots() {
        let element = Element::new(
            InputIdentity::of_content(b"image"),
            StageAddress::RuntimeImage(VirtualAddress::new(1)),
        );
        let key = FactKey::builder()
            .element(element)
            .kind(FactKind::Name)
            .build();
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(
            json,
            format!(
                r#"{{"element":{},"kind":"name"}}"#,
                serde_json::to_string(&element).unwrap()
            )
        );
        assert_eq!(serde_json::from_str::<FactKey>(&json).unwrap(), key);
        let scoped = key.with_component(FactComponent::Parameter {
            index: ParameterIndex::new(0),
        });
        assert_ne!(scoped, key);
        assert_eq!(
            scoped.component(),
            Some(FactComponent::Parameter {
                index: ParameterIndex::new(0)
            })
        );
        assert_eq!(
            serde_json::from_str::<FactKey>(&serde_json::to_string(&scoped).unwrap()).unwrap(),
            scoped
        );
    }
}
