use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_journal_model::{
    AnalysisRevision, AnalysisRevisionMemberError, AnalysisRevisionSourceError, Sequence,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::CollectionSourceError;

use super::nested::{Emission, Projected};
use super::{CanonicalStoredMembers, StoredObjectModel, StoredScalar};
use crate::codec::SourceError;

impl StoredObjectModel<4> for AnalysisRevision {
    const MEMBERS: [&'static str; 4] = ["canonical", "derived", "incarnation", "view"];
    const FIXED_SCALARS: Option<&'static [StoredScalar; 4]> = Some(&[
        StoredScalar::DecimalString,
        StoredScalar::DecimalString,
        StoredScalar::Sha256,
        StoredScalar::Sha256,
    ]);

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 4>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(
            (0..Self::MEMBERS.len()).all(|index| members.is_text(index)),
        ))
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "each arm admits only the members it names"
    )]
    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 4>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        use AnalysisRevisionMemberError::{Incarnation, Sequence as SequenceFailure, View};

        let projected = match index {
            0 | 1 => members
                .project_field::<Sequence>(index, emission)
                .map_err(|failure| {
                    failure.map_domain(|source| SequenceFailure {
                        member: Self::MEMBERS[index],
                        source,
                    })
                }),
            2 => members
                .project_field::<InputIdentity>(index, emission)
                .map_err(|failure| failure.map_domain(Incarnation)),
            3 => members
                .project_field::<InputIdentity>(index, emission)
                .map_err(|failure| failure.map_domain(View)),
            _ => return Ok(None),
        };
        projected.map_err(|failure| {
            failure.map_domain(|source| {
                AnalysisRevisionSourceError::Members(CollectionSourceError::Element {
                    index,
                    source,
                })
            })
        })
    }
}
