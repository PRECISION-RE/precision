use precision_attribution::DecisionOrigin;
use precision_claims::SourceClass;

/// Decision source established by the request context.
pub(crate) const fn decision_source(origin: DecisionOrigin) -> SourceClass {
    match origin {
        DecisionOrigin::Human => SourceClass::HumanDecision,
        DecisionOrigin::Llm => SourceClass::LlmDecision,
    }
}
