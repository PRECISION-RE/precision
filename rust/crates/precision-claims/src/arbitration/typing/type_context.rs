use crate::{
    ClaimId, DataTypeAssertion, EffectiveValue, FactKey, ScalarValue, TypePropertySupport,
    ValueSupport,
};
use precision_types::{IntegerTypeCheck, TypeComparison, TypeDefinition, TypeId, TypeRelation};
use std::collections::{BTreeMap, BTreeSet};

/// Stable independently arbitrated definitions consulted by type assertion consumers.
#[derive(Default)]
pub(in crate::arbitration) struct TypeContext {
    graph: BTreeMap<TypeId, TypeDefinition>,
    properties: BTreeMap<TypeId, Vec<TypePropertySupport>>,
}
impl TypeContext {
    /// Only resolved independent shape and size slots can establish a definition property.
    pub(in crate::arbitration) fn collect<'a>(
        facts: impl IntoIterator<Item = (FactKey, &'a EffectiveValue)>,
    ) -> Self {
        let mut context = Self::default();
        for (fact, value) in facts {
            let Some(type_id) = fact.element().type_id() else {
                continue;
            };
            let EffectiveValue::DataType {
                assertion: ScalarValue::Resolved { support },
            } = value
            else {
                continue;
            };
            let previous = context.graph.get(&type_id).copied().unwrap_or_default();
            let (shape, size) = match support.value() {
                DataTypeAssertion::Shape { shape } => (Some(*shape), previous.size()),
                DataTypeAssertion::Size { bits } => (previous.shape(), Some(*bits)),
                _ => continue,
            };
            context.graph.insert(
                type_id,
                TypeDefinition::builder()
                    .maybe_shape(shape)
                    .maybe_size(size)
                    .build(),
            );
            context.properties.entry(type_id).or_default().push(
                TypePropertySupport::builder()
                    .fact(fact)
                    .support(support.clone())
                    .build(),
            );
        }
        context
    }
    /// No inequality-only refutation when the referenced definitions are unavailable.
    pub(in crate::arbitration) fn contradicts(
        &self,
        left: Option<TypeId>,
        right: Option<TypeId>,
    ) -> bool {
        let (Some(left), Some(right)) = (left, right) else {
            return false;
        };
        matches!(
            TypeComparison::compare(left, right, &self.graph).relation(),
            TypeRelation::Incompatible { .. }
        )
    }
    /// Every consulted effective property accompanies the typed comparison witness.
    pub(in crate::arbitration) fn evidence<T>(
        &self,
        declarations: &[ValueSupport<T>],
        evidence: &[ValueSupport<T>],
        reference: impl Fn(&T) -> Option<TypeId>,
    ) -> (Vec<TypeComparison>, Vec<TypePropertySupport>, Vec<ClaimId>) {
        let mut comparisons = BTreeSet::new();
        let mut definitions = BTreeSet::new();
        for declaration in declarations {
            for proof in evidence {
                let (Some(left), Some(right)) =
                    (reference(proof.value()), reference(declaration.value()))
                else {
                    continue;
                };
                let comparison = TypeComparison::compare(left, right, &self.graph);
                if matches!(comparison.relation(), TypeRelation::Incompatible { .. }) {
                    definitions.extend(comparison.definitions().iter().copied());
                    comparisons.insert(comparison);
                }
            }
        }
        let (properties, claims) = self.definition_support(definitions);
        (comparisons.into_iter().collect(), properties, claims)
    }
    /// Exact integer observations never refute declarations without known primitive range evidence.
    pub(in crate::arbitration) fn integer_contradicts(
        &self,
        proof: &DataTypeAssertion,
        declaration: &DataTypeAssertion,
    ) -> bool {
        let (Some(value), Some(type_id)) =
            (proof.observed_integer(), declaration.referenced_type())
        else {
            return false;
        };
        proof.fact_component() == declaration.fact_component()
            && IntegerTypeCheck::check(value, type_id, &self.graph)
                .violation()
                .is_some()
    }
    /// Range witnesses retain the exact value and every definition supporting the exclusion.
    pub(in crate::arbitration) fn integer_evidence(
        &self,
        declarations: &[ValueSupport<DataTypeAssertion>],
        evidence: &[ValueSupport<DataTypeAssertion>],
    ) -> (
        Vec<IntegerTypeCheck>,
        Vec<TypePropertySupport>,
        Vec<ClaimId>,
    ) {
        let mut checks = BTreeSet::new();
        let mut definitions = BTreeSet::new();
        for declaration in declarations {
            for proof in evidence {
                let (Some(value), Some(type_id)) = (
                    proof.value().observed_integer(),
                    declaration.value().referenced_type(),
                ) else {
                    continue;
                };
                if proof.value().fact_component() != declaration.value().fact_component() {
                    continue;
                }
                let checked = IntegerTypeCheck::check(value, type_id, &self.graph);
                if checked.violation().is_some() {
                    definitions.extend(checked.definitions().iter().copied());
                    checks.insert(checked);
                }
            }
        }
        let (properties, claims) = self.definition_support(definitions);
        (checks.into_iter().collect(), properties, claims)
    }
    fn definition_support(
        &self,
        definitions: BTreeSet<TypeId>,
    ) -> (Vec<TypePropertySupport>, Vec<ClaimId>) {
        let properties: Vec<_> = definitions
            .into_iter()
            .filter_map(|identity| self.properties.get(&identity))
            .flatten()
            .cloned()
            .collect();
        let claims = properties
            .iter()
            .flat_map(|property| property.support().claims())
            .copied()
            .collect();
        (properties, claims)
    }
}
