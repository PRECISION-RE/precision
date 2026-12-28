use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed constraint fields shared by owned and scoped evidence.
#[derive(Debug)]
pub(in crate::arbitration) enum ConstraintViolationProjection<'a> {
    PrototypeLayout {
        issues: &'a dyn WireValue,
        properties: &'a dyn WireValue,
    },
    DataLayout {
        issues: &'a dyn WireValue,
        properties: &'a dyn WireValue,
    },
    DataTypeEvidence {
        declarations: &'a dyn WireValue,
        evidence: &'a dyn WireValue,
        comparisons: Option<&'a dyn WireValue>,
        integers: Option<&'a dyn WireValue>,
        definitions: Option<&'a dyn WireValue>,
    },
    PrototypeEvidence {
        declarations: &'a dyn WireValue,
        evidence: &'a dyn WireValue,
        comparisons: Option<&'a dyn WireValue>,
        definitions: Option<&'a dyn WireValue>,
    },
    CallingConventionProof {
        effective: &'a dyn WireValue,
        proofs: &'a dyn WireValue,
    },
    FunctionOverlap {
        functions: &'a dyn WireValue,
    },
}

impl WireValue for ConstraintViolationProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for ConstraintViolationProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("constraint"),
            WireNode::Text(WireText::Utf8(self.kind())),
        )?;
        self.visit_payload(&mut |name, value| visit_child(value, &mut |node| visitor(name, node)))
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("constraint"),
            &WireNode::Text(WireText::Utf8(self.kind())),
        )?;
        self.visit_payload(visitor)
    }
}

impl ConstraintViolationProjection<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Self::PrototypeLayout { .. } => "prototype_layout",
            Self::DataLayout { .. } => "data_layout",
            Self::DataTypeEvidence { .. } => "data_type_evidence",
            Self::PrototypeEvidence { .. } => "prototype_evidence",
            Self::CallingConventionProof { .. } => "calling_convention_proof",
            Self::FunctionOverlap { .. } => "function_overlap",
        }
    }
    fn visit_payload(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        match self {
            Self::PrototypeLayout { issues, properties }
            | Self::DataLayout { issues, properties } => {
                field(visitor, "issues", *issues)?;
                field(visitor, "properties", *properties)?;
            }
            Self::DataTypeEvidence {
                declarations,
                evidence,
                comparisons,
                integers,
                definitions,
            } => {
                field(visitor, "declarations", *declarations)?;
                field(visitor, "evidence", *evidence)?;
                optional_field(visitor, "comparisons", *comparisons)?;
                optional_field(visitor, "integers", *integers)?;
                optional_field(visitor, "definitions", *definitions)?;
            }
            Self::PrototypeEvidence {
                declarations,
                evidence,
                comparisons,
                definitions,
            } => {
                field(visitor, "declarations", *declarations)?;
                field(visitor, "evidence", *evidence)?;
                optional_field(visitor, "comparisons", *comparisons)?;
                optional_field(visitor, "definitions", *definitions)?;
            }
            Self::CallingConventionProof { effective, proofs } => {
                field(visitor, "effective", *effective)?;
                field(visitor, "proofs", *proofs)?;
            }
            Self::FunctionOverlap { functions } => field(visitor, "functions", *functions)?,
        }
        std::ops::ControlFlow::Continue(())
    }
}

fn field(
    visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    name: &'static str,
    value: &dyn WireValue,
) -> std::ops::ControlFlow<()> {
    visitor(WireText::Utf8(name), value)
}

fn optional_field(
    visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    name: &'static str,
    value: Option<&dyn WireValue>,
) -> std::ops::ControlFlow<()> {
    match value {
        Some(value) => field(visitor, name, value),
        None => std::ops::ControlFlow::Continue(()),
    }
}
