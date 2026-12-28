use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId, Producer};
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    SourceError, StoredObjectModel,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    BufferedModelError, CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::RetentionLimit;
use super::cycle_namespaces_source::CycleNamespacesSource;

/// Reconstructible reason a retained namespace cannot supply current support.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Error,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(tag = "cause", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = PendingCauseView)]
#[wire_source(error = PendingCauseSourceError, constructed, borrowed, buffered_error = PendingCauseBufferedSourceError)]
pub enum PendingCause {
    /// An actual observed outcome changed.
    #[error("observed reads changed")]
    ChangedReads,
    /// Selected recipe has no retained complete result.
    #[error("selected output is missing")]
    MissingOutput,
    /// Retained output requires actual reconstruction in this operations instance.
    #[error("selected producer requires reconstruction")]
    ReconstructionRequired,
    /// Invocation is active or was interrupted before publication.
    #[error("producer invocation has no accepted publication")]
    Invoking,
    /// Registered implementation is unavailable.
    #[error("producer {producer:?} is unavailable")]
    UnavailableProducer {
        /// Exact required implementation.
        producer: Producer,
    },
    /// Actual complete provider or request identity differs.
    #[error("selected recipe identity changed")]
    RecipeChanged,
    /// Observed output under the same semantic recipe differs from the confirmed output.
    #[error("observed output differs from the confirmed output; confirm it to accept the output")]
    Drift {
        /// Digest of the item rows last confirmed for the namespace.
        confirmed: InputIdentity,
        /// Digest of the item rows the publication observed.
        observed: InputIdentity,
    },
    /// No trusted confirmed baseline exists for the namespace: its history left the active catalogue, and the
    /// retained output is only a candidate until an attributed confirmation establishes a baseline.
    #[error("no confirmed baseline exists for the retained output; confirm it to establish one")]
    BaselineUnavailable {
        /// Digest of the item rows the publication retained as the candidate.
        candidate: InputIdentity,
        /// Address of the evidence of the candidate, which the confirmation binds beside the candidate.
        evidence: EvidenceAddress,
    },
    /// The retained output exceeds a per-namespace bound lowered after it was admitted, so it is held outside current
    /// support without being loaded; raising the bound releases it.
    #[error("retained output exceeds the {limit} retention bound")]
    RetentionBound {
        /// The bound the namespace exceeds.
        limit: RetentionLimit,
    },
    /// Component lacks a declared sound finite solver.
    #[error("unresolved producer dependency cycle")]
    Cycle {
        /// Complete prospective component in stable namespace order.
        #[wire_source(model = CycleNamespacesSource)]
        namespaces: Vec<NamespaceId>,
    },
}

const UNIT_CAUSES: [(&str, &[u8]); 5] = [
    ("changed_reads", b"\"changed_reads\""),
    ("invoking", b"\"invoking\""),
    ("missing_output", b"\"missing_output\""),
    ("recipe_changed", b"\"recipe_changed\""),
    ("reconstruction_required", b"\"reconstruction_required\""),
];

fn unit_cause<A: ResourceAdmission + ?Sized>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
) -> Option<&'static [u8]> {
    UNIT_CAUSES
        .iter()
        .find_map(|&(tag, bytes)| members.has_text(0, tag).then_some(bytes))
}

impl StoredObjectModel<1> for PendingCause {
    const MEMBERS: [&'static str; 1] = ["cause"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(unit_cause(members).is_some()))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        if index != 0 {
            return Ok(None);
        }
        let Some(tag) = unit_cause(members) else {
            return Ok(None);
        };
        if let Some((_, sink)) = emission {
            sink.accept(tag)
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(Projection::Completed))
    }
}

impl StoredObjectModel<2> for PendingCause {
    const MEMBERS: [&'static str; 2] = ["cause", "namespaces"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        if members.has_text(0, "cycle") {
            members.is_text_array(1)
        } else {
            Ok(ControlFlow::Continue(false))
        }
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        match index {
            0 => {
                if let Some((_, sink)) = emission {
                    sink.accept(b"\"cycle\"")
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(Projection::Completed))
            }
            1 => members
                .project_sequence::<NamespaceId>(index, emission)
                .map_err(|failure| {
                    failure.map_domain(|source| {
                        let field = PendingCauseSourceErrorCyclePayloadError::Field0 {
                            source: Box::new(ModelProjectionError::Domain { source }),
                        };
                        let payload = ObjectModelError::Members(CollectionSourceError::Element {
                            index: 0,
                            source: field,
                        });
                        PendingCauseSourceError::PayloadCycle {
                            source: Box::new(ModelProjectionError::Domain {
                                source: BufferedModelError::Domain { source: payload },
                            }),
                        }
                    })
                }),
            _ => Ok(None),
        }
    }
}

impl StoredObjectModel<3> for PendingCause {
    const MEMBERS: [&'static str; 3] = ["cause", "confirmed", "observed"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(members.has_text(0, "drift")))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        match index {
            0 => {
                if let Some((_, sink)) = emission {
                    sink.accept(b"\"drift\"")
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(Projection::Completed))
            }
            1 | 2 => {
                let literal_emission = emission.as_mut().map(|(mode, sink)| {
                    let sink: &mut dyn EmissionSink = &mut **sink;
                    (*mode, sink)
                });
                if let Some(projected) =
                    members.project_sha256_literal(index, false, literal_emission)?
                {
                    return Ok(Some(projected));
                }
                members
                    .project_field::<InputIdentity>(index, emission)
                    .map_err(|failure| {
                        failure.map_domain(|source| {
                            let source = Box::new(ModelProjectionError::Domain { source });
                            let field = if index == 1 {
                                PendingCauseSourceErrorDriftPayloadError::Field0 { source }
                            } else {
                                PendingCauseSourceErrorDriftPayloadError::Field1 { source }
                            };
                            let payload =
                                ObjectModelError::Members(CollectionSourceError::Element {
                                    index: index - 1,
                                    source: field,
                                });
                            PendingCauseSourceError::PayloadDrift {
                                source: Box::new(ModelProjectionError::Domain {
                                    source: BufferedModelError::Domain { source: payload },
                                }),
                            }
                        })
                    })
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_project_format::SourceDocument;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::{WireNode, project};

    #[test]
    fn complete_cycle_membership_stays_charged_through_its_source_consumer() {
        let mut namespaces: Vec<_> = (0_u64..64)
            .map(|ordinal| NamespaceId::new(InputIdentity::of_content(&ordinal.to_be_bytes())))
            .collect();
        namespaces.sort_unstable();
        let member_count = namespaces.len();
        let bytes =
            precision_project_format::encode_record(&PendingCause::Cycle { namespaces }).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let mut consumed = 0;
        let mut consume = |value: &dyn precision_wire_model::WireValue| {
            let outer = memory.retained_bytes();
            let mut comparison = precision_project_format::CompareSink::new(&bytes);
            precision_project_format::emit_scoped(
                value,
                precision_project_format::EmissionMode::Record,
                &mut comparison,
            )
            .unwrap();
            comparison.finish().unwrap();
            project(value, &mut |node| {
                if let WireNode::Object(object) = node {
                    object.visit_members(&mut |name, member| {
                        if name
                            .try_equals("namespaces")
                            .unwrap()
                            .continue_value()
                            .expect("field name comparison must complete")
                            && let WireNode::Sequence(sequence) = member
                        {
                            let required = (member_count * size_of::<NamespaceId>()) as u64;
                            assert!(
                                memory.retained_bytes() >= outer + required,
                                "cycle storage must remain charged during its consumer"
                            );
                            assert_eq!(
                                sequence.visit_elements(&mut |_| {
                                    consumed += 1;
                                    ControlFlow::Continue(())
                                }),
                                ControlFlow::Continue(())
                            );
                        }
                        ControlFlow::Continue(())
                    })
                } else {
                    ControlFlow::Continue(())
                }
            })
            .unwrap();
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        };
        document
            .with_model::<PendingCause, Infallible>(&mut consume)
            .unwrap();
        document
            .with_model::<precision_wire_model::Buffered<PendingCause>, Infallible>(&mut consume)
            .unwrap();
        assert_eq!(consumed, member_count * 2);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_late_invalid_cycle_member_refuses_before_the_consumer() {
        use precision_wire_model::{Buffered, SequenceModelError, SourceModel};
        use std::error::Error;

        fn has_indexed_refusal<E: Error + 'static>(error: &dyn Error) -> bool {
            let mut cause = error.source();
            while let Some(source) = cause {
                if let Some(sequence) = source.downcast_ref::<SequenceModelError<E>>() {
                    return matches!(
                        sequence,
                        SequenceModelError::Elements(CollectionSourceError::Element {
                            index: 64,
                            ..
                        })
                    );
                }
                cause = source.source();
            }
            false
        }

        let namespace = NamespaceId::new(InputIdentity::of_content(b"valid"));
        let mut members = vec![serde_json::to_value(namespace).unwrap(); 64];
        members.push(serde_json::json!("invalid"));
        let bytes =
            serde_json::to_vec(&serde_json::json!({ "cause": "cycle", "namespaces": members }))
                .unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let mut calls = 0;
        let mut visit = |_: &dyn precision_wire_model::WireValue| {
            calls += 1;
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        };
        let direct = document
            .with_model::<PendingCause, Infallible>(&mut visit)
            .unwrap_err();
        assert!(has_indexed_refusal::<<NamespaceId as SourceModel>::Error>(
            &direct
        ));
        let buffered = document
            .with_model::<Buffered<PendingCause>, Infallible>(&mut visit)
            .unwrap_err();
        assert!(has_indexed_refusal::<
            <Buffered<NamespaceId> as SourceModel>::Error,
        >(&buffered));
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
