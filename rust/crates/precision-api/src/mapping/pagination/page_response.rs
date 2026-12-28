use buffa::Message;
use precision_contract::precision::{
    analysis::v1 as wire, pagination::v1::PageRefusal, query::v1 as query,
};
use serde::Serialize;

/// Owned response collections that can be measured and recovered without cloning their payloads.
pub(crate) trait PageResponse: Message + Serialize {
    type Item: Serialize;
    fn items(&self) -> &[Self::Item];
    fn refusals(&self) -> &[PageRefusal];
    fn into_parts(self) -> (Vec<Self::Item>, Vec<PageRefusal>);
}

macro_rules! response_items {
    ($response:ty, $field:ident, $item:ty) => {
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
    };
}

response_items!(query::SearchStringsResponse, strings, query::StringMatch);
response_items!(query::ReferencesResponse, references, query::Reference);
response_items!(query::ListFunctionsResponse, functions, query::Function);
response_items!(query::CodeResponse, lines, query::CodeLine);
response_items!(
    wire::DisassembleLinearResponse,
    lines,
    wire::InstructionLine
);
response_items!(
    wire::ListNativeNamespacesResponse,
    namespaces,
    wire::NativeNamespaceSummary
);
response_items!(
    wire::ListNativeNamespaceClaimsResponse,
    claims,
    precision_contract::precision::annotation::v1::ClaimRecord
);
response_items!(wire::ListNativeClaimOwnersResponse, namespaces, String);
response_items!(
    wire::ListNativeInvocationsResponse,
    invocations,
    wire::NativeInvocationObservation
);
response_items!(
    wire::ListNativeSelectionsResponse,
    selections,
    wire::NativeSelectedAnalysis
);
response_items!(
    wire::ListNativeNamespaceEvidenceResponse,
    rows,
    wire::NativeEvidenceRow
);
response_items!(
    precision_contract::precision::annotation::v1::GetExaminedEvidenceResponse,
    namespaces,
    precision_contract::precision::annotation::v1::NamespaceEvidence
);
