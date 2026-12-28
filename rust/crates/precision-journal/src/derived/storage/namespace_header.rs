use precision_binary_model::InputIdentity;
#[cfg(test)]
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredObjectModel, decode_record,
};
#[cfg(test)]
use precision_resource_bounds::ScopedMemory;
#[cfg(test)]
use precision_resource_bounds::{ResourceAdmission, ResourceBounds};
#[cfg(test)]
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::ops::ControlFlow;

use super::kind_counts::KindCounts;
use crate::AnalysisRevision;
#[cfg(test)]
use crate::derived::DerivedError;
use crate::derived::{DerivedRecipe, NamespaceEvidenceMemo, NamespaceState};

/// Header row of one namespace: recipe, state, execution view, counts and the digest of its item rows.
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
#[serde(deny_unknown_fields)]
#[wire(view = NamespaceHeaderView)]
#[wire_source(error = NamespaceHeaderSourceError)]
pub(crate) struct NamespaceHeader {
    /// Actual realisation and reconstruction metadata.
    pub(crate) recipe: DerivedRecipe,
    /// Current arbitration eligibility.
    pub(crate) state: NamespaceState,
    /// Original accepted execution view, absent before a complete result exists.
    pub(crate) read_revision: Option<AnalysisRevision>,
    /// Qualification mapping, present exactly when the namespace is qualified.
    pub(crate) mapping: Option<InputIdentity>,
    /// Evidence memo, present exactly when the namespace is qualified.
    pub(crate) evidence: Option<NamespaceEvidenceMemo>,
    /// Key and value bytes of the item and index rows of the namespace.
    pub(crate) bytes: u64,
    /// Sum of the stored value lengths of the item rows, each row stored as the canonical record of its kind: the
    /// pass memory the namespace retains. Keys and index rows are not counted.
    pub(crate) memory: u64,
    /// Item rows of each kind.
    pub(crate) counts: KindCounts,
    /// Digest of the item rows in key order.
    pub(crate) content_digest: InputIdentity,
    /// Digest of the item rows last confirmed for this namespace; the baseline that drift is detected against.
    pub(crate) confirmed_content_digest: Option<InputIdentity>,
}

#[cfg(test)]
impl StoredObjectModel<10> for NamespaceHeader {
    const MEMBERS: [&'static str; 10] = [
        "bytes",
        "confirmed_content_digest",
        "content_digest",
        "counts",
        "evidence",
        "mapping",
        "memory",
        "read_revision",
        "recipe",
        "state",
    ];

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        macro_rules! field {
            ($project:expr, $error:ident) => {
                $project.map_err(|failure| {
                    failure.map_domain(|source| {
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index,
                            source: NamespaceHeaderSourceError::$error {
                                source: Box::new(ModelProjectionError::Domain { source }),
                            },
                        })
                    })
                })
            };
        }
        if matches!(index, 1 | 2 | 5) {
            let literal_emission = emission.as_mut().map(|(mode, sink)| {
                let sink: &mut dyn EmissionSink = &mut **sink;
                (*mode, sink)
            });
            if let Some(projected) =
                members.project_sha256_literal(index, index != 2, literal_emission)?
            {
                return Ok(Some(projected));
            }
        }
        match index {
            0 => field!(members.project_unsigned_number(index, emission), Field5),
            1 => field!(
                members.project_field::<Option<InputIdentity>>(index, emission),
                Field9
            ),
            2 => field!(
                members.project_field::<InputIdentity>(index, emission),
                Field8
            ),
            3 => field!(
                members.project_object::<KindCounts, 6>(index, emission),
                Field7
            ),
            4 => field!(
                members.project_optional_object::<NamespaceEvidenceMemo, 2>(index, emission),
                Field4
            ),
            5 => field!(
                members.project_field::<Option<InputIdentity>>(index, emission),
                Field3
            ),
            6 => field!(members.project_unsigned_number(index, emission), Field6),
            7 => field!(
                members.project_optional_object::<AnalysisRevision, 4>(index, emission),
                Field2
            ),
            8 => field!(
                members.project_object::<DerivedRecipe, 11>(index, emission),
                Field0
            ),
            9 => field!(
                NamespaceState::project_stored_member(members, index, emission),
                Field1
            ),
            _ => Ok(None),
        }
    }
}

impl NamespaceHeader {
    /// Materializes metadata after the shared fixed verification projection succeeds.
    ///
    /// # Errors
    ///
    /// Original fixed projection, canonical source and owned decoding failures.
    #[cfg(test)]
    pub(crate) fn decode(bytes: &[u8], bounds: &ResourceBounds) -> Result<Self, DerivedError> {
        let memory = ScopedMemory::new(bounds);
        let ControlFlow::Continue(()) = Self::validate_in(bytes, &memory)? else {
            panic!("header validation stopped");
        };
        Ok(decode_record(bytes)?)
    }

    /// Validates shared header source eligibility inside the caller's live account.
    ///
    /// # Errors
    /// Original fixed projection or canonical source refusal.
    #[cfg(test)]
    pub(crate) fn validate_in(
        bytes: &[u8],
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<ControlFlow<()>, DerivedError> {
        Self::read_revision_present_in(bytes, memory).map(|flow| flow.map_continue(|_| ()))
    }

    /// Accepted execution presence from the common bounded header verification source.
    ///
    /// # Errors
    /// Original fixed projection or canonical source refusal.
    #[cfg(test)]
    pub(crate) fn read_revision_present_in(
        bytes: &[u8],
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<ControlFlow<(), bool>, DerivedError> {
        let mut present = false;
        let ControlFlow::Continue(outcome) =
            super::namespace_measures::NamespaceMeasures::with_source(bytes, memory, |header| {
                present = header.read_revision_present;
                Ok::<_, std::convert::Infallible>(())
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        outcome.unwrap_or_else(|never| match never {});
        Ok(ControlFlow::Continue(present))
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::ResourceBounds;

    use super::NamespaceHeader;
    use crate::derived::DerivedError;

    fn refusal(bytes: &[u8]) -> DerivedError {
        NamespaceHeader::decode(bytes, &ResourceBounds::default()).unwrap_err()
    }

    #[test]
    fn bytes_that_are_no_json_are_refused_by_the_document_stage() {
        use precision_project_format::{
            Expectation, GrammarError, SourceError, SourceKind, StoredRootError,
        };

        for (bytes, offset, expected) in [
            (&b"{\"recipe\":"[..], 10, Expectation::Value),
            (&b""[..], 0, Expectation::Value),
        ] {
            let DerivedError::StoredSource(StoredRootError::Source {
                source: SourceError::Grammar(grammar),
            }) = refusal(bytes)
            else {
                panic!("the incomplete document must retain its grammar cause");
            };
            assert_eq!(
                grammar,
                GrammarError {
                    offset,
                    expected,
                    found: SourceKind::End
                }
            );
        }
    }

    #[test]
    fn a_document_that_is_no_header_is_refused_by_the_model_stage() {
        for bytes in [&b"[]"[..], b"{}", b"{\"unknown\":1}", b"null"] {
            assert!(
                matches!(refusal(bytes), DerivedError::StoredRow(_)),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn deeply_nested_content_in_a_header_is_refused_without_native_recursion() {
        let nested = format!(
            "{{\"unknown\":{}0{}}}",
            "[".repeat(100_000),
            "]".repeat(100_000)
        );
        assert!(matches!(
            refusal(nested.as_bytes()),
            DerivedError::StoredRow(_)
        ));
    }

    #[test]
    fn a_pass_memory_below_the_scratch_the_validation_needs_is_a_resource_refusal() {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(precision_resource_bounds::ResourceBound::PassMemory, 1);
        let nested = format!("{{\"unknown\":{}0{}}}", "[".repeat(1000), "]".repeat(1000));
        let failure = NamespaceHeader::decode(nested.as_bytes(), &bounds).unwrap_err();
        assert!(failure.is_resource_refusal(), "{failure:?}");
    }
}
