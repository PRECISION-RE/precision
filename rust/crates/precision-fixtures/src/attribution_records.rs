use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
};

/// A record of a client and an author, with no language model.
#[must_use]
pub fn human(client: &str, author: &str) -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new(client).unwrap())
        .author(AuthorName::new(author).unwrap())
        .build()
}

/// A record of a client and an author with a declared model that took the decision.
#[must_use]
pub fn llm(client: &str, author: &str, model: &str) -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new(client).unwrap())
        .author(AuthorName::new(author).unwrap())
        .llm(LlmParticipation::new(
            Some(ModelName::new(model).unwrap()),
            DecisionOrigin::Llm,
        ))
        .build()
}
