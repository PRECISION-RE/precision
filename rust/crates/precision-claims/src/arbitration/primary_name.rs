use serde::Serialize;

use super::name_support::NameSupport;

/// The primary name of an element after arbitration.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PrimaryName {
    /// No live claim proposes a primary name.
    Absent,
    /// One name won.
    Resolved {
        /// The winning name and the claims that assert it.
        name: NameSupport,
    },
    /// Several names tie; none is effective.
    Unresolved {
        /// The tied names, sorted by name.
        candidates: Vec<NameSupport>,
    },
}

impl PrimaryName {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::primary_name_view::PrimaryNameView<'_> {
        super::primary_name_view::PrimaryNameView::new(self)
    }

    fn projection(&self) -> super::primary_name_projection::PrimaryNameProjection<'_> {
        match self {
            Self::Absent => super::primary_name_projection::PrimaryNameProjection::Absent,
            Self::Resolved { name } => {
                super::primary_name_projection::PrimaryNameProjection::Resolved(name)
            }
            Self::Unresolved { candidates } => {
                super::primary_name_projection::PrimaryNameProjection::Unresolved(candidates)
            }
        }
    }
}

impl precision_wire_model::WireValue for PrimaryName {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl precision_wire_model::WireObject for PrimaryName {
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
