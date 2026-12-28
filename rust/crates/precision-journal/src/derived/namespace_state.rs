use std::{convert::Infallible, ops::ControlFlow};

use super::PendingCause;
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    SourceError, StoredObjectModel,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    BufferedModelError, CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

/// Current support eligibility, independent of retained result bytes.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = NamespaceStateView)]
#[wire_source(error = NamespaceStateSourceError)]
pub enum NamespaceState {
    /// Complete outputs with valid observed reads.
    Current,
    /// Retained outputs excluded until a qualified execution succeeds.
    Pending {
        /// Actual reconstructible exclusion cause.
        cause: PendingCause,
    },
}

impl NamespaceState {
    pub(super) const CURRENT_STORED: &'static [u8] = br#"{"state":"current"}"#;

    pub(super) fn project_stored_member<A: ResourceAdmission + ?Sized, const N: usize>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<
        Option<Projection>,
        ModelSourceError<A::Error, NamespaceStateSourceError, EmissionError>,
    > {
        let literals: &[&[u8]] = &[
            Self::CURRENT_STORED,
            br#"{"cause":{"cause":"retention_bound","limit":"entry_count"},"state":"pending"}"#,
            br#"{"cause":{"cause":"retention_bound","limit":"pass_memory"},"state":"pending"}"#,
        ];
        for literal in literals {
            let literal_emission = emission.as_mut().map(|(mode, sink)| {
                let sink: &mut dyn EmissionSink = &mut **sink;
                (*mode, sink)
            });
            if let Some(projected) =
                members.project_object_literal(index, literal, literal_emission)?
            {
                return Ok(Some(projected));
            }
        }
        members.project_object_with_alternative::<Self, 1, 2>(index, emission)
    }
}

impl StoredObjectModel<1> for NamespaceState {
    const MEMBERS: [&'static str; 1] = ["state"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(members.has_text(0, "current")))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        _: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        if index != 0 {
            return Ok(None);
        }
        if let Some((_, sink)) = emission {
            sink.accept(b"\"current\"")
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(Projection::Completed))
    }
}

impl StoredObjectModel<2> for NamespaceState {
    const MEMBERS: [&'static str; 2] = ["cause", "state"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(members.has_text(1, "pending")))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        match index {
            0 => {
                let cause = if members.has_object_prefix(index, br#"{"cause":"drift""#) {
                    members.project_object::<PendingCause, 3>(index, emission)
                } else {
                    members.project_object_with_alternative::<PendingCause, 1, 2>(index, emission)
                };
                cause.map_err(|source| {
                    source.map_domain(|source| {
                        let cause = NamespaceStateSourceErrorPendingPayloadError::Field0 {
                            source: Box::new(ModelProjectionError::Domain { source }),
                        };
                        let payload = ObjectModelError::Members(CollectionSourceError::Element {
                            index: 0,
                            source: cause,
                        });
                        NamespaceStateSourceError::PayloadPending {
                            source: Box::new(ModelProjectionError::Domain {
                                source: BufferedModelError::Domain { source: payload },
                            }),
                        }
                    })
                })
            }
            1 => {
                if let Some((_, sink)) = emission {
                    sink.accept(b"\"pending\"")
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(Projection::Completed))
            }
            _ => Ok(None),
        }
    }
}
