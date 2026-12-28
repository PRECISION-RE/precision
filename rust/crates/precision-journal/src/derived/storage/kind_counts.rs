use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredObjectModel, StoredScalar,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

/// Number of item rows of each kind under one namespace header.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = KindCountsView)]
#[wire_source(error = KindCountsSourceError)]
pub(crate) struct KindCounts {
    /// Claim rows.
    pub(crate) claims: u64,
    /// Read observation rows.
    pub(crate) reads: u64,
    /// Reference rows.
    pub(crate) references: u64,
    /// Return read rows.
    pub(crate) return_reads: u64,
    /// Return query rows.
    pub(crate) return_queries: u64,
    /// Refusal rows.
    pub(crate) refusals: u64,
}

impl StoredObjectModel<6> for KindCounts {
    const MEMBERS: [&'static str; 6] = [
        "claims",
        "reads",
        "references",
        "refusals",
        "return_queries",
        "return_reads",
    ];
    const FIXED_SCALARS: Option<&'static [StoredScalar; 6]> =
        Some(&[StoredScalar::UnsignedNumber; 6]);

    #[expect(
        clippy::unreachable,
        reason = "the first check admits only declared member indexes"
    )]
    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 6>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        if index >= Self::MEMBERS.len() {
            return Ok(None);
        }
        members
            .project_unsigned_number(index, emission)
            .map_err(|failure| {
                failure.map_domain(|source| {
                    let source = Box::new(ModelProjectionError::Domain { source });
                    let source = match index {
                        0 => KindCountsSourceError::Field0 { source },
                        1 => KindCountsSourceError::Field1 { source },
                        2 => KindCountsSourceError::Field2 { source },
                        3 => KindCountsSourceError::Field5 { source },
                        4 => KindCountsSourceError::Field4 { source },
                        5 => KindCountsSourceError::Field3 { source },
                        _ => unreachable!("validated member index"),
                    };
                    ObjectModelError::Members(CollectionSourceError::Element { index, source })
                })
            })
    }
}

impl KindCounts {
    /// Mutable count of one declared item kind.
    pub(crate) fn counter_mut(&mut self, kind: super::RowKind) -> &mut u64 {
        match kind {
            super::RowKind::Claim => &mut self.claims,
            super::RowKind::Read => &mut self.reads,
            super::RowKind::Reference => &mut self.references,
            super::RowKind::ReturnRead => &mut self.return_reads,
            super::RowKind::ReturnQuery => &mut self.return_queries,
            super::RowKind::Refusal => &mut self.refusals,
        }
    }

    /// Number of item rows of every kind.
    #[cfg(test)]
    pub(crate) fn total(&self) -> u64 {
        self.claims
            .saturating_add(self.reads)
            .saturating_add(self.references)
            .saturating_add(self.return_reads)
            .saturating_add(self.return_queries)
            .saturating_add(self.refusals)
    }
}
