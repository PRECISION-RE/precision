//! Read back the standing of the claim named by a successful receipt.

use connectrpc::client::ClientTransport;
use precision_attribution::AttributionRecord;
use precision_contract::precision::annotation::v1 as wire;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalBody;

use super::RawCall;

const UNKNOWN: &str =
    "Decision recorded. Its current effect could not be verified. Check get-facts before retrying.";

impl RawCall {
    /// Gives a client the reason a recorded decision does not fully apply.
    ///
    /// The original receipt remains authoritative. This reads the current standing by
    /// claim ID, which can reflect an edit made since recording. It never repeats a write.
    /// Returns no notice for a fully effective claim or an operation without a decision.
    pub async fn decision_notice(
        transport: &impl ClientTransport<Error = connectrpc::ConnectError, ResponseBody = LocalBody>,
        who: &AttributionRecord,
        path: &str,
        body: &str,
        answer: &str,
        bounds: &ResourceBounds,
    ) -> Option<&'static str> {
        let subject = if path == wire::ANNOTATION_SERVICE_DECIDE_FACT_SPEC.procedure {
            serde_json::from_str::<wire::DecideFactRequest>(body)
                .map(|request| request.subject.into_option())
        } else if path == wire::ANNOTATION_SERVICE_RENAME_FUNCTION_SPEC.procedure {
            serde_json::from_str::<wire::RenameFunctionRequest>(body)
                .map(|request| request.element.into_option().map(address))
        } else if path == wire::ANNOTATION_SERVICE_COMMENT_ADDRESS_SPEC.procedure {
            serde_json::from_str::<wire::CommentAddressRequest>(body)
                .map(|request| request.element.into_option().map(address))
        } else {
            return None;
        };
        let Some((request, claim)) = prepare(subject, answer) else {
            return Some(UNKNOWN);
        };
        let facts = match Self::send_bounded(
            transport,
            who,
            wire::ANNOTATION_SERVICE_GET_FACTS_SPEC.procedure,
            &request,
            bounds,
        )
        .await
        {
            Ok(facts) => facts,
            Err(error) => {
                tracing::debug!(
                    code = error.code(),
                    "the standing of a recorded decision is unavailable"
                );
                return Some(UNKNOWN);
            }
        };
        notice(&claim, &facts)
    }
}

fn address(element: precision_contract::precision::location::v1::ElementRef) -> wire::SubjectRef {
    wire::SubjectRef {
        subject: Some(wire::subject_ref::Subject::from(element)),
        ..wire::SubjectRef::default()
    }
}

fn prepare(
    subject: Result<Option<wire::SubjectRef>, serde_json::Error>,
    answer: &str,
) -> Option<(String, String)> {
    let subject = subject.ok()??;
    let receipt: serde_json::Value = serde_json::from_str(answer).ok()?;
    let claim = receipt.get("receipt")?.get("claimId")?.as_str()?;
    if claim.is_empty() {
        return None;
    }
    let body = wire::GetFactsRequest {
        subject: subject.into(),
        ..wire::GetFactsRequest::default()
    };
    Some((serde_json::to_string(&body).ok()?, claim.to_owned()))
}

fn notice(claim: &str, facts: &str) -> Option<&'static str> {
    use wire::ClaimStanding as Standing;
    let Ok(facts) = serde_json::from_str::<wire::GetFactsResponse>(facts) else {
        return Some(UNKNOWN);
    };
    let mut matched = facts
        .facts
        .iter()
        .flat_map(|fact| &fact.standings)
        .filter(|item| item.claim_id == claim);
    let status = matched.next().and_then(|item| item.standing.as_known());
    if matched.next().is_some() {
        return Some(UNKNOWN);
    }
    Some(match status {
        Some(Standing::CLAIM_STANDING_EFFECTIVE) => return None,
        Some(Standing::CLAIM_STANDING_PARTIALLY_EFFECTIVE) => {
            "Decision recorded. Only part of the asserted membership is currently effective."
        }
        Some(Standing::CLAIM_STANDING_OVERRULED) => {
            "Decision recorded without effect. Other evidence that outranks or contradicts it currently overrules the claim."
        }
        Some(Standing::CLAIM_STANDING_TIED) => {
            "Decision recorded. Equally ranked evidence leaves the fact unresolved."
        }
        Some(Standing::CLAIM_STANDING_INAPPLICABLE) => {
            "Decision recorded without effect. Its input or image anchor does not apply."
        }
        Some(Standing::CLAIM_STANDING_UNRANKED) => {
            "Decision recorded without effect. The policy gives this source no rank for this fact."
        }
        Some(Standing::CLAIM_STANDING_RETRACTED) => {
            "Decision recorded without effect. The claim is currently withdrawn."
        }
        Some(Standing::CLAIM_STANDING_DISABLED) => {
            "Decision recorded without effect. The source is currently disabled."
        }
        Some(Standing::CLAIM_STANDING_UNSPECIFIED) | None => UNKNOWN,
    })
}
