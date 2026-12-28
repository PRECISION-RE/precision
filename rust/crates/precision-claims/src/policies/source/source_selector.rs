use bon::Builder;
use serde::{Deserialize, Serialize};

use crate::{ClaimContent, OverrideTarget, ProducerName, ProducerVersion, SourceClass};

/// Source class with optional exact producer, version and kind-or-fact filters.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = SourceSelectorView)]
pub struct SourceSelector {
    source: SourceClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    producer: Option<ProducerName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<ProducerVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<OverrideTarget>,
}

impl SourceSelector {
    /// Class whose assertions the selector addresses.
    #[must_use]
    pub const fn source(&self) -> SourceClass {
        self.source
    }

    /// Exact stable producer name, absent for every producer in the source class.
    #[must_use]
    pub const fn producer(&self) -> Option<&ProducerName> {
        self.producer.as_ref()
    }

    /// Exact producer version, absent for every version.
    #[must_use]
    pub const fn version(&self) -> Option<&ProducerVersion> {
        self.version.as_ref()
    }

    /// Exact kind or complete fact scope, absent for every fact of the source.
    #[must_use]
    pub const fn target(&self) -> Option<&OverrideTarget> {
        self.target.as_ref()
    }

    /// Whether retained source metadata and the complete fact match every filter.
    #[must_use]
    pub fn covers(&self, content: &ClaimContent) -> bool {
        self.source == content.source()
            && self
                .producer
                .as_ref()
                .is_none_or(|name| name == content.producer().name())
            && self
                .version
                .as_ref()
                .is_none_or(|version| version == content.producer().version())
            && self
                .target
                .as_ref()
                .is_none_or(|target| target.covers(&content.fact()))
    }

    /// Whether one possible assertion can satisfy both selectors.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.source == other.source
            && self
                .producer
                .as_ref()
                .zip(other.producer.as_ref())
                .is_none_or(|(left, right)| left == right)
            && self
                .version
                .as_ref()
                .zip(other.version.as_ref())
                .is_none_or(|(left, right)| left == right)
            && match (&self.target, &other.target) {
                (None, _) | (_, None) => true,
                (Some(OverrideTarget::Kind { kind }), Some(right)) => *kind == right.kind(),
                (Some(left), Some(OverrideTarget::Kind { kind })) => left.kind() == *kind,
                (
                    Some(OverrideTarget::Fact { fact: left }),
                    Some(OverrideTarget::Fact { fact: right }),
                ) => left == right,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::SourceSelector;
    use crate::{
        ClaimContent, Element, EvidenceClass, FactKey, FactKind, FactValue, NameRole,
        OverrideTarget, Producer, ProducerName, ProducerVersion, SourceClass, SymbolName,
    };
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    fn content(source: SourceClass, name: &str, version: &str, address: u64) -> ClaimContent {
        let attribution = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("author").unwrap())
            .build();
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"source"),
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ))
            .value(FactValue::Name {
                name: SymbolName::new("retained").unwrap(),
                role: NameRole::Primary,
            })
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new(name).unwrap())
                    .version(ProducerVersion::new(version).unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&attribution))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap()
    }

    #[test]
    fn exact_filters_preserve_the_full_source_and_fact_identity() {
        let original = content(SourceClass::DebugInformation, "parser", "1", 1);
        let selector = SourceSelector::builder()
            .source(original.source())
            .producer(original.producer().name().clone())
            .version(original.producer().version().clone())
            .target(OverrideTarget::Fact {
                fact: original.fact(),
            })
            .build();
        assert!(selector.covers(&original));
        assert_eq!(selector.source(), original.source());
        assert_eq!(selector.producer(), Some(original.producer().name()));
        assert_eq!(selector.version(), Some(original.producer().version()));
        assert_eq!(
            selector.target(),
            Some(&OverrideTarget::Fact {
                fact: original.fact()
            })
        );
        for different in [
            content(SourceClass::AnalysisHeuristic, "parser", "1", 1),
            content(SourceClass::DebugInformation, "other", "1", 1),
            content(SourceClass::DebugInformation, "parser", "2", 1),
            content(SourceClass::DebugInformation, "parser", "1", 2),
        ] {
            assert!(!selector.covers(&different));
        }
        assert_eq!(
            serde_json::from_value::<SourceSelector>(serde_json::to_value(&selector).unwrap())
                .unwrap(),
            selector
        );
        let broad = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .build();
        assert!(broad.covers(&original));
        assert_eq!(
            serde_json::to_value(&broad).unwrap(),
            serde_json::json!({"source":"debug_information"})
        );
        assert!(
            serde_json::from_value::<SourceSelector>(
                serde_json::json!({"source":"debug_information","ignored":true})
            )
            .is_err()
        );
    }

    #[test]
    fn intersections_agree_with_an_independent_finite_source_and_fact_universe() {
        let sources = [
            SourceClass::DebugInformation,
            SourceClass::AnalysisHeuristic,
        ];
        let facts = [1, 2]
            .into_iter()
            .flat_map(|address| {
                [FactKind::Name, FactKind::Comment].map(|kind| {
                    FactKey::builder()
                        .element(content(sources[0], "parser", "1", address).element())
                        .kind(kind)
                        .build()
                })
            })
            .collect::<Vec<_>>();
        let targets = [
            None,
            Some(OverrideTarget::Kind {
                kind: FactKind::Name,
            }),
            Some(OverrideTarget::Kind {
                kind: FactKind::Comment,
            }),
            Some(OverrideTarget::Fact { fact: facts[0] }),
            Some(OverrideTarget::Fact { fact: facts[3] }),
        ];
        let mut selectors = Vec::new();
        for source in sources {
            for name in [None, Some("parser"), Some("other")] {
                for version in [None, Some("1"), Some("2")] {
                    for target in targets {
                        selectors.push(
                            SourceSelector::builder()
                                .source(source)
                                .maybe_producer(name.map(|name| ProducerName::new(name).unwrap()))
                                .maybe_version(
                                    version.map(|version| ProducerVersion::new(version).unwrap()),
                                )
                                .maybe_target(target)
                                .build(),
                        );
                    }
                }
            }
        }
        let accepts =
            |selector: &SourceSelector, source, name: &str, version: &str, fact: &FactKey| {
                selector.source() == source
                    && selector
                        .producer()
                        .is_none_or(|expected| expected.as_str() == name)
                    && selector
                        .version()
                        .is_none_or(|expected| expected.as_str() == version)
                    && selector.target().is_none_or(|target| match target {
                        OverrideTarget::Kind { kind } => *kind == fact.kind(),
                        OverrideTarget::Fact { fact: expected } => expected == fact,
                    })
            };
        for left in &selectors {
            for right in &selectors {
                let mut witness = false;
                for source in sources {
                    for name in ["parser", "other"] {
                        for version in ["1", "2"] {
                            for fact in &facts {
                                witness |= accepts(left, source, name, version, fact)
                                    && accepts(right, source, name, version, fact);
                            }
                        }
                    }
                }
                assert_eq!(left.overlaps(right), witness);
                assert_eq!(left.overlaps(right), right.overlaps(left));
            }
        }
    }

    #[test]
    fn independent_components_do_not_overlap_without_the_exact_complete_scope() {
        let element = Element::Type {
            type_id: precision_types::TypeId::from_digest([7; 32]),
        };
        let first = FactKey::builder()
            .element(element)
            .kind(FactKind::DataType)
            .build()
            .with_component(crate::FactComponent::Field {
                index: precision_types::FieldIndex::new(0),
                property: precision_types::FieldProperty::Name,
            });
        let other = FactKey::builder()
            .element(element)
            .kind(FactKind::DataType)
            .build()
            .with_component(crate::FactComponent::Field {
                index: precision_types::FieldIndex::new(0),
                property: precision_types::FieldProperty::Type,
            });
        let scoped = |fact| {
            SourceSelector::builder()
                .source(SourceClass::DebugInformation)
                .target(OverrideTarget::Fact { fact })
                .build()
        };
        assert!(!scoped(first).overlaps(&scoped(other)));
        let kind = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .target(OverrideTarget::Kind {
                kind: FactKind::DataType,
            })
            .build();
        assert!(kind.overlaps(&scoped(first)));
        assert!(kind.overlaps(&scoped(other)));
        let version_only = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .version(ProducerVersion::new("1").unwrap())
            .build();
        assert!(version_only.covers(&content(
            SourceClass::DebugInformation,
            "any-producer",
            "1",
            1
        )));
        assert!(!version_only.covers(&content(
            SourceClass::DebugInformation,
            "any-producer",
            "2",
            1
        )));
    }
}
