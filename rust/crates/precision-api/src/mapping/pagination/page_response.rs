use buffa::{Message, MessageName};
use precision_contract::precision::{
    analysis::v1 as wire, annotation::v1 as annotation, pagination::v1::PageRefusal,
    query::v1 as query,
};
use serde::Serialize;

/// Owned response collections that can be measured and recovered without cloning their payloads.
pub(crate) trait PageResponse: Message + Serialize {
    type Item: Serialize;
    fn items(&self) -> &[Self::Item];
    fn refusals(&self) -> &[PageRefusal];
    fn into_parts(self) -> (Vec<Self::Item>, Vec<PageRefusal>);
}

/// Implements [`PageResponse`] for every paged response and states, once for each, where it lists its items.
///
/// A response can hold other lists beside its items, so the field is named and never guessed.
macro_rules! paged_responses {
    ($(($response:ty, $field:ident, $item:ty)),+ $(,)?) => {
        $(
            impl PageResponse for $response {
                type Item = $item;
                fn items(&self) -> &[Self::Item] {
                    &self.$field
                }
                fn refusals(&self) -> &[PageRefusal] {
                    &self.refusals
                }
                fn into_parts(self) -> (Vec<Self::Item>, Vec<PageRefusal>) {
                    (self.$field, self.refusals)
                }
            }
        )+

        /// The full name of each paged response, with the name of the field that lists its items.
        const ITEM_MEMBERS: &[(&str, &str)] =
            &[$((<$response as MessageName>::FULL_NAME, stringify!($field))),+];
    };
}

paged_responses!(
    (query::SearchStringsResponse, strings, query::StringMatch),
    (query::ReferencesResponse, references, query::Reference),
    (query::ListFunctionsResponse, functions, query::Function),
    (query::CodeResponse, lines, query::CodeLine),
    (
        wire::DisassembleLinearResponse,
        lines,
        wire::InstructionLine
    ),
    (
        wire::ListNativeNamespacesResponse,
        namespaces,
        wire::NativeNamespaceSummary
    ),
    (
        wire::ListNativeNamespaceClaimsResponse,
        claims,
        annotation::ClaimRecord
    ),
    (wire::ListNativeClaimOwnersResponse, namespaces, String),
    (
        wire::ListNativeInvocationsResponse,
        invocations,
        wire::NativeInvocationObservation
    ),
    (
        wire::ListNativeSelectionsResponse,
        selections,
        wire::NativeSelectedAnalysis
    ),
    (
        wire::ListNativeNamespaceEvidenceResponse,
        rows,
        wire::NativeEvidenceRow
    ),
    (
        annotation::GetExaminedEvidenceResponse,
        namespaces,
        annotation::NamespaceEvidence
    ),
);

/// The member of the paged response `response` that lists its items, `None` when no listing answers it.
///
/// `response` is the full name of the message.
/// The `ProtoJSON` name of each item field is its field name.
#[must_use]
pub fn page_items_member(response: &str) -> Option<&'static str> {
    ITEM_MEMBERS
        .iter()
        .find(|(name, _)| *name == response)
        .map(|&(_, member)| member)
}

/// Every paged response with the member that lists its items.
#[must_use]
pub fn page_item_members() -> &'static [(&'static str, &'static str)] {
    ITEM_MEMBERS
}
