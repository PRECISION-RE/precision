//! Wire projections of the paged native listings: the items of a fitted page, the refusals under the response
//! bound, and the token of the next page.

use precision_claims::SelectedAnalysis;
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::pagination::v1::PageRefusal;
#[cfg(test)]
use precision_journal::NamespaceSummary;
use precision_journal::{AnalysisRevision, NamespaceEvidenceRef};
use precision_operations::{InvocationObservation, OperationError};

use super::super::super::{ClaimMapping, tracked_attribution_mapping::TrackedAttributionMapping};
use super::super::{AnalysisEvidenceMapping, AnalysisRevisionMapping};
use super::NativeAnalysisMapping;
use super::NativeQualificationMapping;
use super::NativeRecipeMapping;
use super::admission::NativeProjectionAdmission;
#[cfg(test)]
use super::resource_mapping::NativeResourceMapping;

/// The response of each paged native listing, built from one fitted page.
pub(crate) struct NativeListingMapping;

impl NativeListingMapping {
    /// Selected record copied only after its complete nested storage admission.
    pub(crate) fn project_selection(
        value: &SelectedAnalysis,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<wire::NativeSelectedAnalysis, connectrpc::ConnectError> {
        NativeProjectionAdmission::selection(value, budget).map_err(crate::ErrorCodes::of)?;
        Ok(Self::selection(value))
    }

    /// Claim copied only after its complete nested storage admission.
    pub(crate) fn project_claim(
        value: &precision_claims::Claim,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<precision_contract::precision::annotation::v1::ClaimRecord, connectrpc::ConnectError>
    {
        NativeProjectionAdmission::claim(value, budget).map_err(crate::ErrorCodes::of)?;
        Ok(Self::claim(value))
    }

    /// Stored review evidence uses the same read and reference admissions as live namespace rows.
    pub(crate) fn project_examined_evidence(
        value: &precision_claims::NamespaceEvidence,
        address: precision_claims::EvidenceAddress,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<
        precision_contract::precision::annotation::v1::NamespaceEvidence,
        connectrpc::ConnectError,
    > {
        NativeProjectionAdmission::examined_evidence(value, address, budget)
            .map_err(crate::ErrorCodes::of)?;
        Ok(super::super::ExaminedAnalysisMapping::evidence(
            value, address,
        ))
    }

    /// Evidence row copied only after its complete nested storage admission.
    pub(crate) fn project_evidence(
        value: NamespaceEvidenceRef<'_>,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<wire::NativeEvidenceRow, connectrpc::ConnectError> {
        NativeProjectionAdmission::evidence(value, budget).map_err(crate::ErrorCodes::of)?;
        Ok(Self::evidence_row(value))
    }

    /// Namespace identity copied after its string storage admission.
    pub(crate) fn project_owner(
        value: &precision_claims::NamespaceId,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<String, connectrpc::ConnectError> {
        NativeProjectionAdmission::display(value.identity(), budget)
            .map_err(crate::ErrorCodes::of)?;
        Ok(value.identity().to_string())
    }
    /// Invocation page storage admitted before projection beside its retained source.
    pub(crate) fn admit_invocations(
        observations: &[InvocationObservation],
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<(), OperationError> {
        NativeProjectionAdmission::invocation_page(observations, budget)
    }

    /// Namespace summaries of one page, with the revision the page was read under.
    pub(crate) fn namespaces_response(
        revision: AnalysisRevision,
        source: precision_journal::NamespaceSource,
        kept: Vec<wire::NativeNamespaceSummary>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeNamespacesResponse {
        wire::ListNativeNamespacesResponse {
            revision: AnalysisRevisionMapping::revision(revision).into(),
            source: super::NativeSourceMapping::project(source).into(),
            namespaces: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// Claims of one page.
    pub(crate) fn claims_response(
        source: precision_journal::NamespaceSource,
        available: bool,
        kept: Vec<precision_contract::precision::annotation::v1::ClaimRecord>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeNamespaceClaimsResponse {
        wire::ListNativeNamespaceClaimsResponse {
            source: super::NativeSourceMapping::project(source).into(),
            availability: super::NativeSourceMapping::availability(available).into(),
            claims: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// Namespaces that hold the claim.
    pub(crate) fn owners_response(
        kept: Vec<String>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeClaimOwnersResponse {
        wire::ListNativeClaimOwnersResponse {
            namespaces: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// Session invocation observations of one page.
    pub(crate) fn invocations_response(
        kept: Vec<wire::NativeInvocationObservation>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeInvocationsResponse {
        wire::ListNativeInvocationsResponse {
            invocations: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// Selected analyses of one page.
    pub(crate) fn selections_response(
        kept: Vec<wire::NativeSelectedAnalysis>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeSelectionsResponse {
        wire::ListNativeSelectionsResponse {
            selections: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// One page of evidence rows.
    pub(crate) fn evidence_response(
        source: precision_journal::NamespaceSource,
        available: bool,
        kept: Vec<wire::NativeEvidenceRow>,
        refusals: Vec<PageRefusal>,
        next_page_token: String,
    ) -> wire::ListNativeNamespaceEvidenceResponse {
        wire::ListNativeNamespaceEvidenceResponse {
            source: super::NativeSourceMapping::project(source).into(),
            availability: super::NativeSourceMapping::availability(available).into(),
            rows: kept,
            refusals,
            next_page_token,
            ..Default::default()
        }
    }

    /// Owned summary oracle for complete source projection parity.
    #[cfg(test)]
    pub(crate) fn namespace_summary(summary: &NamespaceSummary) -> wire::NativeNamespaceSummary {
        wire::NativeNamespaceSummary {
            namespace_id: summary.namespace.identity().to_string(),
            state: NativeAnalysisMapping::namespace_state(
                &summary.state,
                summary.retention.as_ref(),
            )
            .into(),
            confirmed_content_digest: summary
                .confirmed_content_digest
                .map(|digest| digest.to_string()),
            availability: Some(wire::native_namespace_summary::Availability::Available(
                Box::new(wire::NativeNamespaceProduction {
                    recipe: NativeRecipeMapping::recipe(&summary.recipe).into(),
                    read_revision: summary
                        .read_revision
                        .map(AnalysisRevisionMapping::revision)
                        .into(),
                    bytes: summary.bytes,
                    bytes_verified: summary.bytes_verified,
                    claim_rows: summary.claim_rows,
                    read_rows: summary.read_rows,
                    reference_rows: summary.reference_rows,
                    return_read_rows: summary.return_read_rows,
                    return_query_rows: summary.return_query_rows,
                    refusal_rows: summary.refusal_rows,
                    content_digest: summary.content_digest.to_string(),
                    producing_resources: summary
                        .producing_resources
                        .as_ref()
                        .map(NativeResourceMapping::attestation)
                        .into(),
                    qualification_mapping: summary
                        .qualification_mapping
                        .map(|mapping| mapping.to_string()),
                    ..Default::default()
                }),
            )),
            ..Default::default()
        }
    }

    /// One claim as a listing item.
    pub(crate) fn claim(
        claim: &precision_claims::Claim,
    ) -> precision_contract::precision::annotation::v1::ClaimRecord {
        ClaimMapping::claim(claim)
    }

    /// One selected analysis as a listing item.
    pub(crate) fn selection(selection: &SelectedAnalysis) -> wire::NativeSelectedAnalysis {
        wire::NativeSelectedAnalysis {
            namespace_id: selection.namespace.identity().to_string(),
            request: NativeRecipeMapping::request(&selection.request).into(),
            selected_by: TrackedAttributionMapping::attribution(&selection.selected_by).into(),
            ..Default::default()
        }
    }

    /// One session invocation observation as a listing item.
    pub(crate) fn invocation(
        observation: &InvocationObservation,
    ) -> wire::NativeInvocationObservation {
        wire::NativeInvocationObservation {
            namespace_id: observation.namespace.identity().to_string(),
            revision: AnalysisRevisionMapping::revision(observation.revision).into(),
            state: NativeAnalysisMapping::invocation(&observation.state).into(),
            ..Default::default()
        }
    }

    /// One evidence row as a listing item.
    fn evidence_row(row: NamespaceEvidenceRef<'_>) -> wire::NativeEvidenceRow {
        use wire::native_evidence_row::Row;
        let row = match row {
            NamespaceEvidenceRef::Read(read) => {
                Row::Read(AnalysisEvidenceMapping::read(read).into())
            }
            NamespaceEvidenceRef::Reference(reference) => {
                Row::Reference(AnalysisEvidenceMapping::reference(reference).into())
            }
            NamespaceEvidenceRef::ReturnRead(address) => Row::ReturnRead(address.get()),
            NamespaceEvidenceRef::ReturnQuery(query) => Row::ReturnQuery(
                wire::NativeReturnQuery {
                    selector: AnalysisEvidenceMapping::selector(query.selector()).into(),
                    suppressed: query.suppressed(),
                    ..Default::default()
                }
                .into(),
            ),
            NamespaceEvidenceRef::Refusal(refusal) => {
                Row::Refusal(NativeQualificationMapping::refusal(refusal).into())
            }
        };
        wire::NativeEvidenceRow {
            row: Some(row),
            ..Default::default()
        }
    }
}
