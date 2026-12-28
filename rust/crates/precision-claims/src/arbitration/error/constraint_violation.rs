use super::super::boundary_support::BoundarySupport;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Cross-fact consistency failure with every participating effective value retained.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error, Serialize, Deserialize)]
#[serde(tag = "constraint", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstraintViolation {
    /// Parameter components contradict an explicitly fixed prototype count.
    #[error("effective prototype has parameters outside its fixed list")]
    PrototypeLayout {
        /// Typed failures in canonical parameter order.
        issues: Vec<super::PrototypeLayoutIssue>,
        /// Resolved components with their complete identities and supporting claims.
        properties: Vec<crate::PrototypePropertySupport>,
    },
    /// Contradictory effective properties of one semantic data layout.
    #[error("effective type layout has inconsistent field properties")]
    DataLayout {
        /// Typed failures in canonical order.
        issues: Vec<super::DataLayoutIssue>,
        /// Participating property identities, values and complete support.
        properties: Vec<crate::TypePropertySupport>,
    },
    /// Data declarations contradicted by applicable binary or dynamic evidence.
    #[error("data declaration contradicts applicable layout evidence")]
    DataTypeEvidence {
        /// Selected declarations before refutation.
        declarations: Vec<crate::ValueSupport<crate::DataTypeAssertion>>,
        /// Contradictory applicable evidence, independent of policy rank.
        evidence: Vec<crate::ValueSupport<crate::DataTypeAssertion>>,
        /// Typed comparisons establishing referenced-definition incompatibility.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        comparisons: Vec<precision_types::TypeComparison>,
        /// Exact observed values, declared types and typed integer range failures.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        integers: Vec<precision_types::IntegerTypeCheck>,
        /// Independent definition properties and all supporting claims.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        definitions: Vec<crate::TypePropertySupport>,
    },
    /// Prototype declarations contradicted by applicable binary evidence.
    #[error("prototype declaration contradicts applicable binary evidence")]
    PrototypeEvidence {
        /// Selected declarations before refutation.
        declarations: Vec<crate::ValueSupport<crate::PrototypeAssertion>>,
        /// Contradictory applicable evidence, independent of policy rank.
        evidence: Vec<crate::ValueSupport<crate::PrototypeAssertion>>,
        /// Typed comparisons establishing referenced-definition incompatibility.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        comparisons: Vec<precision_types::TypeComparison>,
        /// Independent definition properties and all supporting claims.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        definitions: Vec<crate::TypePropertySupport>,
    },
    /// Effective convention assertions contradict byte-derived ABI evidence.
    #[error("effective calling convention contradicts binary-derived evidence")]
    CallingConventionProof {
        /// Selected assertions with their claim support.
        effective: Vec<crate::ValueSupport<crate::ConventionAssertion>>,
        /// Contradictory applicable byte proofs, irrespective of policy rank.
        proofs: Vec<crate::ValueSupport<crate::ConventionAssertion>>,
    },
    /// Connected group of effective bodies sharing bytes; members need not all overlap pairwise.
    #[error("effective function boundaries share byte coverage")]
    FunctionOverlap {
        /// Functions in stable fact order, including their bodies and supporting claims.
        functions: Vec<BoundarySupport>,
    },
}

impl ConstraintViolation {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::ConstraintViolationView<'_> {
        super::ConstraintViolationView::new(self)
    }

    fn projection(&self) -> super::ConstraintViolationProjection<'_> {
        use super::ConstraintViolationProjection as Projection;
        match self {
            Self::PrototypeLayout { issues, properties } => {
                Projection::PrototypeLayout { issues, properties }
            }
            Self::DataLayout { issues, properties } => {
                Projection::DataLayout { issues, properties }
            }
            Self::DataTypeEvidence {
                declarations,
                evidence,
                comparisons,
                integers,
                definitions,
            } => Projection::DataTypeEvidence {
                declarations,
                evidence,
                comparisons: (!comparisons.is_empty())
                    .then_some(comparisons as &dyn precision_wire_model::WireValue),
                integers: (!integers.is_empty())
                    .then_some(integers as &dyn precision_wire_model::WireValue),
                definitions: (!definitions.is_empty())
                    .then_some(definitions as &dyn precision_wire_model::WireValue),
            },
            Self::PrototypeEvidence {
                declarations,
                evidence,
                comparisons,
                definitions,
            } => Projection::PrototypeEvidence {
                declarations,
                evidence,
                comparisons: (!comparisons.is_empty())
                    .then_some(comparisons as &dyn precision_wire_model::WireValue),
                definitions: (!definitions.is_empty())
                    .then_some(definitions as &dyn precision_wire_model::WireValue),
            },
            Self::CallingConventionProof { effective, proofs } => {
                Projection::CallingConventionProof { effective, proofs }
            }
            Self::FunctionOverlap { functions } => Projection::FunctionOverlap { functions },
        }
    }
}

impl precision_wire_model::WireValue for ConstraintViolation {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl precision_wire_model::WireObject for ConstraintViolation {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(&self.projection(), visitor)
    }
}
