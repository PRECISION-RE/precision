use super::{Conflict, conflict_acknowledgement_wire::ConflictAcknowledgementWire};
use crate::{
    Claim, ClaimStatus, ConflictAcknowledgementError, ConflictResolutionAction, KindPolicy,
};
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

/// Immutable acknowledgement retaining complete participant values, provenance and applicable policy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "ConflictAcknowledgementWire")]
pub struct ConflictAcknowledgement {
    conflict: Conflict,
    policy: KindPolicy,
    claims: Vec<Claim>,
    reviewed_by: TrackedAttribution,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolution: Option<ConflictResolutionAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<crate::ExaminedAnalysis>,
}
#[bon::bon]
impl ConflictAcknowledgement {
    /// Complete review snapshot admitted before canonical persistence.
    ///
    /// # Errors
    /// [`ConflictAcknowledgementError`] for inconsistent evidence, participants or human action.
    #[builder]
    pub fn new(
        conflict: Conflict,
        policy: KindPolicy,
        claims: Vec<Claim>,
        reviewed_by: TrackedAttribution,
        resolution: Option<ConflictResolutionAction>,
        analysis: Option<crate::ExaminedAnalysis>,
    ) -> Result<Self, ConflictAcknowledgementError> {
        if let Some(examined) = &analysis {
            examined.validate()?;
        }
        conflict.validate()?;
        policy.validate_for(conflict.fact().kind())?;
        if !claims
            .iter()
            .map(Claim::id)
            .eq(conflict.claims().iter().copied())
        {
            return Err(ConflictAcknowledgementError::ParticipantMismatch {
                expected: conflict.claims().to_vec(),
                found: claims.iter().map(Claim::id).collect(),
            });
        }
        if let Some(claim) = claims
            .iter()
            .find(|claim| claim.status() != ClaimStatus::Active)
        {
            return Err(ConflictAcknowledgementError::RetractedParticipant { claim: claim.id() });
        }
        let resolution = resolution.map(ConflictResolutionAction::canonicalize);
        if let Some(action) = &resolution {
            action
                .validate_for(&conflict, &claims, &reviewed_by, analysis.as_ref())
                .map_err(ConflictAcknowledgementError::Resolution)?;
        }
        Ok(Self {
            conflict,
            policy,
            claims,
            reviewed_by,
            resolution,
            analysis,
        })
    }
    /// Complete arbitration evidence examined by the reviewer.
    #[must_use]
    pub const fn conflict(&self) -> &Conflict {
        &self.conflict
    }
    /// Applicable fact policy at the review.
    #[must_use]
    pub const fn policy(&self) -> &KindPolicy {
        &self.policy
    }
    /// Original participant values, source metadata and tracked attribution in identifier order.
    #[must_use]
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }
    /// Original coherent examined view and complete qualified owner witnesses.
    #[must_use]
    pub const fn analysis(&self) -> Option<&crate::ExaminedAnalysis> {
        self.analysis.as_ref()
    }
    /// Reviewer identity at the project's retained tracking level.
    #[must_use]
    pub const fn reviewed_by(&self) -> &TrackedAttribution {
        &self.reviewed_by
    }
    /// Complete applied human action, absent for attention-only acknowledgement.
    #[must_use]
    pub const fn resolution(&self) -> Option<&ConflictResolutionAction> {
        self.resolution.as_ref()
    }
    /// Whether the exact arbitration evidence and policy still match this review.
    #[must_use]
    pub fn applies_to(&self, conflict: &Conflict, policy: &KindPolicy) -> bool {
        self.conflict == *conflict && self.policy == *policy
    }
}
impl TryFrom<ConflictAcknowledgementWire> for ConflictAcknowledgement {
    type Error = ConflictAcknowledgementError;
    fn try_from(wire: ConflictAcknowledgementWire) -> Result<Self, Self::Error> {
        Self::builder()
            .conflict(wire.conflict)
            .policy(wire.policy)
            .claims(wire.claims)
            .reviewed_by(wire.reviewed_by)
            .maybe_resolution(wire.resolution)
            .maybe_analysis(wire.analysis)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClaimContent, Element, EvidenceClass, FactValue, NameRole, Policy, Producer, ProducerName,
        ProducerVersion, SourceClass, SymbolName, resolve,
    };
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    fn record() -> AttributionRecord {
        AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("alice").unwrap())
            .build()
    }
    fn participants() -> Vec<Claim> {
        let mut claims: Vec<_> = ["first", "second"]
            .into_iter()
            .map(|name| {
                Claim::new(
                    ClaimContent::builder()
                        .bounds(&precision_resource_bounds::ResourceBounds::default())
                        .element(Element::new(
                            InputIdentity::of_content(b"image"),
                            StageAddress::RuntimeImage(VirtualAddress::new(1)),
                        ))
                        .value(FactValue::Name {
                            name: SymbolName::new(name).unwrap(),
                            role: NameRole::Primary,
                        })
                        .source(SourceClass::AnalysisHeuristic)
                        .evidence(EvidenceClass::Exact)
                        .producer(
                            Producer::builder()
                                .name(ProducerName::new("analysis").unwrap())
                                .version(ProducerVersion::new("1.0.0").unwrap())
                                .build(),
                        )
                        .attribution(TrackingLevel::Complete.project(&record()))
                        .build()
                        .unwrap(),
                )
            })
            .collect();
        claims.sort_unstable_by_key(Claim::id);
        claims
    }
    fn conflict(claims: &[Claim]) -> Conflict {
        resolve(
            claims,
            &Policy::default(),
            &[InputIdentity::of_content(b"image")],
        )
        .conflicts()[0]
            .clone()
    }
    fn review(claims: Vec<Claim>) -> Result<ConflictAcknowledgement, ConflictAcknowledgementError> {
        let conflict = conflict(&participants());
        let policy = Policy::default().for_fact(&conflict.fact()).clone();
        ConflictAcknowledgement::builder()
            .conflict(conflict)
            .policy(policy)
            .claims(claims)
            .reviewed_by(TrackingLevel::Complete.project(&record()))
            .build()
    }

    #[test]
    fn acknowledgements_retain_original_tracking_complete_claims_and_exact_policy() {
        let claims = participants();
        let conflict = conflict(&claims);
        let policy = Policy::default().for_fact(&conflict.fact()).clone();
        for level in [
            TrackingLevel::Complete,
            TrackingLevel::Reduced,
            TrackingLevel::Minimal,
        ] {
            let reviewer = level.project(&record());
            let acknowledgement = ConflictAcknowledgement::builder()
                .conflict(conflict.clone())
                .policy(policy.clone())
                .claims(claims.clone())
                .reviewed_by(reviewer.clone())
                .build()
                .unwrap();
            let bytes = serde_json::to_vec(&acknowledgement).unwrap();
            let restored: ConflictAcknowledgement = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(restored, acknowledgement);
            assert_eq!(restored.reviewed_by(), &reviewer);
            assert_eq!(restored.claims(), claims);
            assert_eq!(restored.conflict().outcome(), conflict.outcome());
            assert!(restored.applies_to(&conflict, &policy));
            assert!(
                !restored.applies_to(
                    &conflict,
                    &KindPolicy::builder()
                        .combiner(policy.combiner())
                        .ranking(Vec::new())
                        .build()
                )
            );
            let changed_outcome = Conflict::builder()
                .id(conflict.id())
                .fact(conflict.fact())
                .category(conflict.category())
                .claims(conflict.claims().to_vec())
                .outcome(crate::ConflictOutcome::Chosen {
                    claims: vec![conflict.claims()[0]],
                })
                .build();
            assert!(!restored.applies_to(&changed_outcome, &policy));
            let mut json = serde_json::to_value(&acknowledgement).unwrap();
            json["unknown"] = true.into();
            assert!(serde_json::from_value::<ConflictAcknowledgement>(json).is_err());
        }
    }

    #[test]
    fn incomplete_reordered_retracted_or_incompatible_reviews_are_refused_before_storage() {
        let claims = participants();
        assert!(matches!(
            review(Vec::new()),
            Err(ConflictAcknowledgementError::ParticipantMismatch { .. })
        ));
        assert!(matches!(
            review(vec![claims[0].clone()]),
            Err(ConflictAcknowledgementError::ParticipantMismatch { .. })
        ));
        let mut reversed = claims.clone();
        reversed.reverse();
        assert!(matches!(
            review(reversed),
            Err(ConflictAcknowledgementError::ParticipantMismatch { .. })
        ));
        let mut repeated = claims.clone();
        repeated.push(claims[0].clone());
        assert!(matches!(
            review(repeated),
            Err(ConflictAcknowledgementError::ParticipantMismatch { .. })
        ));
        let mut retracted = claims.clone();
        retracted[0] = retracted[0].clone().retracted();
        assert!(matches!(
            review(retracted),
            Err(ConflictAcknowledgementError::RetractedParticipant { .. })
        ));
        let conflict = conflict(&claims);
        assert!(matches!(
            ConflictAcknowledgement::builder()
                .conflict(conflict)
                .policy(
                    KindPolicy::builder()
                        .combiner(crate::Combiner::KeepAll)
                        .ranking(Vec::new())
                        .build()
                )
                .claims(claims)
                .reviewed_by(TrackingLevel::Complete.project(&record()))
                .build(),
            Err(ConflictAcknowledgementError::Policy(_))
        ));
        let acknowledgement = review(participants()).unwrap();
        let mut stored = serde_json::to_value(&acknowledgement).unwrap();
        stored["claims"] = serde_json::json!([]);
        assert!(serde_json::from_value::<ConflictAcknowledgement>(stored).is_err());
    }

    #[test]
    fn acknowledgements_keep_complete_examined_evidence_and_legacy_absence() {
        let originals = participants();
        let conflict = conflict(&originals);
        let examined = crate::test_support::examined_analysis();
        let review = ConflictAcknowledgement::builder()
            .policy(Policy::default().for_fact(&conflict.fact()).clone())
            .conflict(conflict)
            .claims(originals)
            .reviewed_by(TrackingLevel::Complete.project(&record()))
            .analysis(examined.clone())
            .build()
            .unwrap();
        assert_eq!(review.analysis(), Some(&examined));
        let mut encoded = serde_json::to_value(&review).unwrap();
        assert_eq!(
            serde_json::from_value::<ConflictAcknowledgement>(encoded.clone()).unwrap(),
            review
        );
        encoded.as_object_mut().unwrap().remove("analysis");
        let legacy: ConflictAcknowledgement = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(legacy.analysis(), None);
        assert_eq!(serde_json::to_value(legacy).unwrap(), encoded);
    }

    #[test]
    fn a_human_action_cannot_omit_or_replace_its_original_examined_analysis() {
        let originals = participants();
        let conflict = conflict(&originals);
        let who = TrackingLevel::Complete.project(&record());
        let examined = crate::test_support::examined_analysis();
        for (retained, offered) in [
            (Some(examined.clone()), None),
            (None, Some(examined.clone())),
        ] {
            let decision = crate::ClaimDecision::builder()
                .conflict(conflict.id())
                .predecessors(conflict.claims().to_vec())
                .maybe_analysis(offered.clone())
                .build()
                .unwrap();
            let claim = Claim::new(
                ClaimContent::builder()
                    .element(originals[0].content().element())
                    .value(originals[0].content().value().clone())
                    .source(SourceClass::HumanDecision)
                    .producer(originals[0].content().producer().clone())
                    .attribution(who.clone())
                    .evidence(EvidenceClass::Exact)
                    .decision(decision)
                    .bounds(&precision_resource_bounds::ResourceBounds::default())
                    .build()
                    .unwrap(),
            );
            let id = claim.id();
            let error = ConflictAcknowledgement::builder()
                .conflict(conflict.clone())
                .claims(originals.clone())
                .policy(Policy::default().for_fact(&conflict.fact()).clone())
                .reviewed_by(who.clone())
                .resolution(ConflictResolutionAction::Claims {
                    claims: vec![claim],
                })
                .maybe_analysis(retained.clone())
                .build()
                .unwrap_err();
            assert!(matches!(error,
                ConflictAcknowledgementError::Resolution(crate::ConflictResolutionError::AnalysisMismatch {
                    claim, expected, actual
                }) if claim == id && expected.as_deref() == retained.as_ref() && actual.as_deref() == offered.as_ref()
            ));
        }
    }

    fn referenced_analysis(
        address: &[u8],
        realisation: &[u8],
        view: &[u8],
    ) -> crate::ExaminedAnalysis {
        use crate::{
            EvidenceAddress, ExaminedAnalysis, ExaminedNamespaceEntry, ExaminedNamespaceReference,
            NamespaceId, RealisationDigest,
        };
        let revision = precision_journal_model::AnalysisRevision::builder()
            .canonical(precision_journal_model::Sequence::NONE)
            .incarnation(InputIdentity::of_content(b"decision-test-store"))
            .derived(precision_journal_model::Sequence::NONE)
            .view(InputIdentity::of_content(b"decision-test-view"))
            .build();
        let reference = ExaminedNamespaceReference::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(
                b"decision-namespace",
            )))
            .digest(crate::EvidenceDigest::new(InputIdentity::of_content(
                b"decision-content",
            )))
            .realisation(RealisationDigest::new(InputIdentity::of_content(
                realisation,
            )))
            .read_revision(
                precision_journal_model::AnalysisRevision::builder()
                    .canonical(precision_journal_model::Sequence::NONE)
                    .incarnation(InputIdentity::of_content(b"decision-test-store"))
                    .derived(precision_journal_model::Sequence::NONE)
                    .view(InputIdentity::of_content(view))
                    .build(),
            )
            .address(EvidenceAddress::new(InputIdentity::of_content(address)))
            .build();
        ExaminedAnalysis::builder()
            .revision(revision)
            .namespaces(vec![ExaminedNamespaceEntry::Referenced(reference)])
            .build()
    }

    fn decided_acknowledgement(
        decided: Option<crate::ExaminedAnalysis>,
        held: Option<crate::ExaminedAnalysis>,
    ) -> Result<ConflictAcknowledgement, ConflictAcknowledgementError> {
        let originals = participants();
        let conflict = conflict(&originals);
        let who = TrackingLevel::Complete.project(&record());
        let decision = crate::ClaimDecision::builder()
            .conflict(conflict.id())
            .predecessors(conflict.claims().to_vec())
            .maybe_analysis(decided)
            .build()
            .unwrap();
        let claim = Claim::new(
            ClaimContent::builder()
                .element(originals[0].content().element())
                .value(originals[0].content().value().clone())
                .source(SourceClass::HumanDecision)
                .producer(originals[0].content().producer().clone())
                .attribution(who.clone())
                .evidence(EvidenceClass::Exact)
                .decision(decision)
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .build()
                .unwrap(),
        );
        ConflictAcknowledgement::builder()
            .policy(Policy::default().for_fact(&conflict.fact()).clone())
            .conflict(conflict)
            .claims(originals)
            .reviewed_by(who)
            .resolution(ConflictResolutionAction::Claims {
                claims: vec![claim],
            })
            .maybe_analysis(held)
            .build()
    }

    #[test]
    fn a_decision_repeats_its_evidence_by_address_and_refuses_another_address() {
        let same_content_other_view = referenced_analysis(b"evidence", b"realisation-a", b"view-a");
        let rebuilt = referenced_analysis(b"evidence", b"realisation-b", b"view-b");
        let other_evidence = referenced_analysis(b"other-evidence", b"realisation-a", b"view-a");
        assert!(
            decided_acknowledgement(Some(same_content_other_view.clone()), Some(rebuilt)).is_ok()
        );
        assert!(matches!(
            decided_acknowledgement(Some(same_content_other_view.clone()), Some(other_evidence)),
            Err(ConflictAcknowledgementError::Resolution(
                crate::ConflictResolutionError::AnalysisMismatch { .. }
            ))
        ));
        assert!(matches!(
            decided_acknowledgement(Some(same_content_other_view), None),
            Err(ConflictAcknowledgementError::Resolution(
                crate::ConflictResolutionError::AnalysisMismatch { .. }
            ))
        ));
    }
}
