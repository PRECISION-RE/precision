//! Paged reads of the analysis state: each page is admitted by the rows it returns, never by the whole catalogue.

use super::super::Operations;
use crate::native::admit_page;
use crate::{InvocationObservation, NativeProducerError, OperationError, SelectionDigest};
use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimId, NamespaceId};
use precision_journal::{
    AnalysisRevision, AnalysisSummary, DerivedError, JournalError, ListingPage, NamespaceSummary,
};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{ResourceRunOwner, ScopedMemory};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

/// A page of the evidence rows of a namespace, each with its ordinal.
type EvidenceRowsPage = ListingPage<InputIdentity, (usize, precision_journal::NamespaceEvidence)>;

#[cfg(test)]
mod tests;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Projects one metadata window under the original source and response account.
    /// A nested source stop remains distinct from the projection result.
    ///
    /// # Errors
    /// Original journal, admission, deadline, projection or publication refusal.
    pub fn namespace_metadata_page_with<O, E>(
        &self,
        request: &precision_journal::NamespaceMetadataPageRequest,
        project: impl FnOnce(
            &precision_journal::NamespaceMetadataPage<'_, '_, '_, precision_pass_host::PassContext>,
            &mut PassBudget<'_>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<std::ops::ControlFlow<(), O>, E>,
    ) -> Result<std::ops::ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        self.namespace_metadata_page_in(request, &owner, &context, project)
    }

    fn namespace_metadata_page_in<O, E>(
        &self,
        request: &precision_journal::NamespaceMetadataPageRequest,
        owner: &ResourceRunOwner,
        context: &PassContext,
        project: impl FnOnce(
            &precision_journal::NamespaceMetadataPage<'_, '_, '_, PassContext>,
            &mut PassBudget<'_>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = ScopedMemory::new(context);
        let mut budget = PassBudget::new(context);
        let checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        let output = self.project.journal().with_namespace_metadata_page(
            request,
            &memory,
            &checkpoint,
            |page| project(page, &mut budget, &checkpoint),
        )?;
        let output = match output {
            std::ops::ControlFlow::Break(()) => return Ok(std::ops::ControlFlow::Break(())),
            std::ops::ControlFlow::Continue(Ok(output)) => output,
            std::ops::ControlFlow::Continue(Err(cause)) => {
                return Ok(std::ops::ControlFlow::Continue(Err(cause)));
            }
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Self::validate_listing(owner)?;
        Ok(std::ops::ControlFlow::Continue(Ok(output)))
    }

    /// Revision, selection count and catalogue totals, admitted by one summary.
    /// A nested source stop returns `ControlFlow::Break` without a summary.
    ///
    /// # Errors
    ///
    /// Journal refusals of the summary read and pass-memory or deadline admission.
    pub fn analysis_summary(&self) -> Result<ControlFlow<(), AnalysisSummary>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let ControlFlow::Continue(summary) = self.project.journal().analysis_summary()? else {
            return Ok(ControlFlow::Break(()));
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admit_page(std::slice::from_ref(&summary), &context)?;
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::validate_listing(&owner)?;
        Ok(ControlFlow::Continue(summary))
    }

    /// The units of the derived catalogue, see [`precision_journal::CatalogUsage`].
    /// A nested source stop returns `ControlFlow::Break` without figures.
    ///
    /// # Errors
    ///
    /// The refusals of the journal reads of the headers, attestations and root.
    pub fn catalog_usage(
        &self,
    ) -> Result<ControlFlow<(), precision_journal::CatalogUsage>, OperationError> {
        Ok(self.project.journal().catalog_usage()?)
    }

    /// The namespaces whose own verification did not fit the pass memory, see
    /// [`precision_journal::Journal::unverified_namespaces`].
    #[must_use]
    pub fn unverified_namespaces(&self) -> Vec<precision_journal::NamespaceUnverified> {
        self.project.journal().unverified_namespaces()
    }

    /// Number of invocation observations the session holds.
    #[must_use]
    pub fn invocation_count(&self) -> usize {
        Self::lock(&self.invocations).len()
    }

    /// Namespace summaries after `after`, at most `limit`, under the revision `binding` when one is given.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// Journal refusals, including a stale binding, and pass-memory or deadline admission.
    pub fn namespace_summary_page(
        &self,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<AnalysisRevision, NamespaceSummary>>, OperationError>
    {
        Self::flatten_operation_projection(self.namespace_summary_page_with(
            binding,
            after,
            limit,
            |page, _| Ok::<_, OperationError>(ControlFlow::Continue(page)),
        )?)
    }

    /// Namespace summaries projected under their retained-source budget.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// # Errors
    /// Journal, retention, projection and final execution-resource refusals.
    pub fn namespace_summary_page_with<O, E>(
        &self,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
        project: impl FnOnce(
            ListingPage<AnalysisRevision, NamespaceSummary>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let ControlFlow::Continue(page) = self
            .project
            .journal()
            .namespace_summaries_page(binding, after, limit)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::project_listing(&owner, &context, page, |page| &page.items, project)
    }

    /// Claims of one namespace after `after`, at most `limit`, under `binding` when one is given: the content, family
    /// and catalogue incarnation the page was issued for.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// Journal refusals, including a missing namespace or a stale binding, and pass-memory or deadline admission.
    pub fn namespace_claims_page(
        &self,
        namespace: NamespaceId,
        binding: Option<InputIdentity>,
        after: Option<ClaimId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<InputIdentity, Claim>>, OperationError> {
        self.namespace_claims_page_with(namespace, binding, after, limit, |page, _| {
            Ok(ControlFlow::Continue(page))
        })
    }

    /// Namespace claims projected under their retained-source budget.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    ///
    /// # Errors
    /// Journal, retention, projection and final execution-resource refusals.
    pub fn namespace_claims_page_with<O>(
        &self,
        namespace: NamespaceId,
        binding: Option<InputIdentity>,
        after: Option<ClaimId>,
        limit: usize,
        project: impl FnOnce(
            ListingPage<InputIdentity, Claim>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, OperationError>,
    ) -> Result<ControlFlow<(), O>, OperationError> {
        let request = precision_journal::PayloadPageRequest::builder()
            .namespace(namespace)
            .source(precision_journal::NamespaceSource::Observed)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        Self::flatten_operation_projection(self.namespace_claims_page_from_with(
            &request,
            |page, budget| {
                let page = page.ok_or_else(|| {
                    JournalError::Derived(DerivedError::MissingNamespace { namespace })
                })?;
                project(page, budget)
            },
        )?)
    }

    /// Projects one explicit production role, preserving unavailable confirmed baselines as `None`.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// # Errors
    /// Original namespace, role binding, source, retention, deadline, projection or publication refusal.
    pub fn namespace_claims_page_from_with<O, E>(
        &self,
        request: &precision_journal::PayloadPageRequest<ClaimId>,
        project: impl FnOnce(
            Option<ListingPage<InputIdentity, Claim>>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let memory = ScopedMemory::new(&context);
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        let source =
            self.project
                .journal()
                .namespace_claims_page_in(request, &memory, &mut checkpoint);
        let ControlFlow::Continue(page) = Self::require_listing_source(request, source)? else {
            return Ok(ControlFlow::Break(()));
        };
        Self::project_listing(
            &owner,
            &context,
            page,
            |page| page.as_ref().map_or(&[], |page| page.items.as_slice()),
            project,
        )
    }

    /// Projects claims one at a time under their live source capacity, then completes the response.
    /// The finish callback sees the binding only after the selected production and all projected rows verify.
    ///
    /// # Errors
    /// Original source, retention, deadline or publication refusal. Projection errors stay separate.
    pub fn project_namespace_claims_page<P, O, E>(
        &self,
        request: &precision_journal::PayloadPageRequest<ClaimId>,
        state: P,
        mut row: impl FnMut(&mut P, &Claim, &mut PassBudget<'_>) -> Result<(), E>,
        finish: impl FnOnce(P, Option<InputIdentity>, &mut PassBudget<'_>) -> Result<O, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError>
    where
        E: std::error::Error + 'static,
    {
        self.project_payload_page(
            request,
            state,
            |memory, checkpoint, state, budget| {
                self.project.journal().visit_namespace_claims_page(
                    request,
                    memory,
                    checkpoint,
                    |claim| row(state, claim, budget),
                )
            },
            finish,
        )
    }

    /// Projects ordinal evidence under the live admission of each stored model.
    ///
    /// # Errors
    /// Original source, ordinal, admission, deadline or publication refusal. Projection errors stay separate.
    pub fn project_namespace_rows_page<P, O, E>(
        &self,
        request: &precision_journal::PayloadPageRequest<usize>,
        kind: precision_journal::EvidenceKind,
        state: P,
        mut row: impl FnMut(
            &mut P,
            usize,
            precision_journal::NamespaceEvidenceRef<'_>,
            &mut PassBudget<'_>,
        ) -> Result<(), E>,
        finish: impl FnOnce(P, Option<InputIdentity>, &mut PassBudget<'_>) -> Result<O, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError>
    where
        E: std::error::Error + 'static,
    {
        self.project_payload_page(
            request,
            state,
            |memory, checkpoint, state, budget| {
                self.project.journal().visit_namespace_rows_page(
                    request,
                    kind,
                    memory,
                    checkpoint,
                    |index, evidence| row(state, index, evidence, budget),
                )
            },
            finish,
        )
    }

    fn project_payload_page<C, P, O, E>(
        &self,
        request: &precision_journal::PayloadPageRequest<C>,
        mut state: P,
        visit: impl FnOnce(
            &ScopedMemory<'_, PassContext>,
            &dyn Fn() -> Result<(), JournalError>,
            &mut P,
            &mut PassBudget<'_>,
        )
            -> Result<ControlFlow<(), Result<Option<InputIdentity>, E>>, JournalError>,
        finish: impl FnOnce(P, Option<InputIdentity>, &mut PassBudget<'_>) -> Result<O, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let memory = ScopedMemory::new(&context);
        let workspace = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<P>(),
                size_of_val(&visit),
                size_of_val(&finish),
                size_of::<Result<ControlFlow<(), Result<Option<InputIdentity>, E>>, JournalError>>(
                ),
                size_of::<Result<O, E>>(),
            ],
        )
        .map_err(DerivedError::from)
        .map_err(JournalError::from)?;
        let _projection = memory
            .reserve(workspace)
            .map_err(DerivedError::from)
            .map_err(JournalError::from)?;
        let mut budget = PassBudget::new(&context);
        let checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        let binding = match visit(&memory, &checkpoint, &mut state, &mut budget) {
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Ok(ControlFlow::Continue(Err(source))) => {
                return Ok(ControlFlow::Continue(Err(source)));
            }
            Ok(ControlFlow::Continue(Ok(binding))) => {
                Self::require_observed_page(request, Ok(binding))?
            }
            Err(source) => Self::require_observed_page(request, Err(source))?,
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let output = match finish(state, binding, &mut budget) {
            Ok(output) => output,
            Err(source) => return Ok(ControlFlow::Continue(Err(source))),
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Self::validate_listing(&owner)?;
        Ok(ControlFlow::Continue(Ok(output)))
    }

    /// Namespaces that hold `claim` after `after`, at most `limit`, under the revision `binding` when one is given.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// Journal refusals, including a stale binding, and pass-memory or deadline admission.
    pub fn claim_owners_page(
        &self,
        claim: ClaimId,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<AnalysisRevision, NamespaceId>>, OperationError> {
        Self::flatten_operation_projection(self.claim_owners_page_with(
            claim,
            binding,
            after,
            limit,
            |page, _| Ok::<_, OperationError>(ControlFlow::Continue(page)),
        )?)
    }

    /// Claim owners projected under their retained-source budget.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// # Errors
    /// Journal, retention, projection and final execution-resource refusals.
    pub fn claim_owners_page_with<O, E>(
        &self,
        claim: ClaimId,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
        project: impl FnOnce(
            ListingPage<AnalysisRevision, NamespaceId>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let ControlFlow::Continue(page) = self
            .project
            .journal()
            .claim_owners_page(claim, binding, after, limit)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::project_listing(&owner, &context, page, |page| &page.items, project)
    }

    /// Invocation observations after `after`, under the session mutation view `binding` when supplied.
    /// A nested projection stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// Stale invocation binding, pass-memory or deadline admission.
    pub fn invocations_page(
        &self,
        binding: Option<crate::InvocationBinding>,
        after: Option<NamespaceId>,
        limit: usize,
    ) -> Result<
        ControlFlow<(), ListingPage<crate::InvocationBinding, InvocationObservation>>,
        OperationError,
    > {
        Self::flatten_operation_projection(self.invocations_page_with(
            binding,
            after,
            limit,
            |page, _budget| Ok::<_, OperationError>(ControlFlow::Continue(page)),
        )?)
    }

    /// Invocation observations of one page, projected under the budget their admission left.
    /// A nested projection stop returns `ControlFlow::Break` before final validation.
    /// The original projection error is returned separately from admission failures.
    ///
    /// # Errors
    ///
    /// Stale invocation binding, pass-memory or deadline admission, and projection refusals.
    pub fn invocations_page_with<O, E>(
        &self,
        binding: Option<crate::InvocationBinding>,
        after: Option<NamespaceId>,
        limit: usize,
        project: impl FnOnce(
            ListingPage<crate::InvocationBinding, InvocationObservation>,
            &mut precision_pass_host::PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let mut budget = PassBudget::new(&context);
        let page = Self::lock(&self.invocations).page(binding, after, limit, &mut budget)?;
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let projected = match project(page, &mut budget) {
            Ok(ControlFlow::Continue(projected)) => projected,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Ok(ControlFlow::Continue(Err(source))),
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Self::validate_listing(&owner)?;
        Ok(ControlFlow::Continue(Ok(projected)))
    }

    /// Evidence rows of one kind below one namespace after ordinal `after`, at most `limit`.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// Journal refusals, including a missing namespace or a stale binding, and pass-memory or deadline admission.
    pub fn namespace_rows_page(
        &self,
        namespace: NamespaceId,
        kind: precision_journal::EvidenceKind,
        binding: Option<InputIdentity>,
        after: Option<usize>,
        limit: usize,
    ) -> Result<ControlFlow<(), EvidenceRowsPage>, OperationError> {
        self.namespace_rows_page_with(namespace, kind, binding, after, limit, |page, _| {
            Ok(ControlFlow::Continue(page))
        })
    }

    /// Namespace evidence projected under its retained-source budget.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    ///
    /// # Errors
    /// Journal, retention, projection and final execution-resource refusals.
    pub fn namespace_rows_page_with<O>(
        &self,
        namespace: NamespaceId,
        kind: precision_journal::EvidenceKind,
        binding: Option<InputIdentity>,
        after: Option<usize>,
        limit: usize,
        project: impl FnOnce(
            ListingPage<InputIdentity, (usize, precision_journal::NamespaceEvidence)>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, OperationError>,
    ) -> Result<ControlFlow<(), O>, OperationError> {
        let request = precision_journal::PayloadPageRequest::builder()
            .namespace(namespace)
            .source(precision_journal::NamespaceSource::Observed)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        Self::flatten_operation_projection(self.namespace_rows_page_from_with(
            &request,
            kind,
            |page, budget| {
                let page = page.ok_or_else(|| {
                    JournalError::Derived(DerivedError::MissingNamespace { namespace })
                })?;
                project(page, budget)
            },
        )?)
    }

    /// Projects explicit-role evidence without conflating an unavailable baseline with an empty page.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// # Errors
    /// Original namespace, source/kind binding, retention, deadline, projection or publication refusal.
    pub fn namespace_rows_page_from_with<O, E>(
        &self,
        request: &precision_journal::PayloadPageRequest<usize>,
        kind: precision_journal::EvidenceKind,
        project: impl FnOnce(
            Option<ListingPage<InputIdentity, (usize, precision_journal::NamespaceEvidence)>>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let memory = ScopedMemory::new(&context);
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        let source =
            self.project
                .journal()
                .namespace_rows_page_in(request, kind, &memory, &mut checkpoint);
        let ControlFlow::Continue(page) = Self::require_listing_source(request, source)? else {
            return Ok(ControlFlow::Break(()));
        };
        Self::project_listing(
            &owner,
            &context,
            page,
            |page| page.as_ref().map_or(&[], |page| page.items.as_slice()),
            project,
        )
    }

    /// Records of the evidence set at `address` after `after`, at most `limit`, each with its position.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// `None` when the evidence stands nowhere. Otherwise the window is admitted by its records, and `project`
    /// renders it under the same pass budget.
    ///
    /// # Errors
    ///
    /// Journal refusals of the window read, pass-memory or deadline admission, and projection.
    pub fn namespace_evidence_window_with<O, E>(
        &self,
        address: precision_claims::EvidenceAddress,
        after: Option<precision_journal::EvidencePosition>,
        limit: usize,
        project: impl FnOnce(
            Vec<(
                precision_journal::EvidencePosition,
                precision_claims::NamespaceEvidence,
            )>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<Option<O>, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let ControlFlow::Continue(window) = self
            .project
            .journal()
            .namespace_evidence_window(address, after, limit)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(window) = window else {
            return Ok(ControlFlow::Continue(Ok(None)));
        };
        Self::project_listing(
            &owner,
            &context,
            window,
            |window| window.as_slice(),
            project,
        )
        .map(|output| output.map_continue(|output| output.map(Some)))
    }

    /// Selections after `after` in namespace key order, at most `limit`, bound to the digest of the whole set.
    /// A nested source stop returns `ControlFlow::Break` before projection.
    /// The original projection error is returned separately from journal and admission failures.
    ///
    /// The manifest is read once: the digest is computed from that read's borrowed set, and only the page
    /// is copied. A continuation issued for another digest is refused as stale.
    ///
    /// # Errors
    ///
    /// Journal refusals of the manifest read, emission of the selection identity, a stale binding,
    /// projection and pass-memory or deadline admission.
    pub fn selections_page_with<O, E>(
        &self,
        after: Option<NamespaceId>,
        limit: usize,
        expected: Option<SelectionDigest>,
        project: impl FnOnce(
            Vec<precision_claims::SelectedAnalysis>,
            SelectionDigest,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        let manifest = self.project.journal().manifest()?;
        let digest = SelectionDigest::of(manifest.selected_analysis_set())
            .map_err(OperationError::SelectionEmission)?;
        if let Some(expected) = expected.filter(|expected| *expected != digest) {
            return Err(OperationError::SelectionStale {
                expected,
                actual: digest,
            });
        }
        let page: Vec<_> = manifest
            .selected_analysis()
            .iter()
            .filter(|selection| after.is_none_or(|last| selection.namespace > last))
            .take(limit)
            .cloned()
            .collect();
        Self::project_listing(&owner, &context, page, Vec::as_slice, |page, budget| {
            project(page, digest, budget)
        })
    }

    fn require_listing_source<C, P>(
        request: &precision_journal::PayloadPageRequest<C>,
        page: Result<ControlFlow<(), Option<P>>, JournalError>,
    ) -> Result<ControlFlow<(), Option<P>>, JournalError> {
        match page {
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Ok(ControlFlow::Continue(page)) => {
                Self::require_observed_page(request, Ok(page)).map(ControlFlow::Continue)
            }
            Err(source) => {
                Self::require_observed_page(request, Err(source)).map(ControlFlow::Continue)
            }
        }
    }

    fn require_observed_page<C, P>(
        request: &precision_journal::PayloadPageRequest<C>,
        page: Result<Option<P>, JournalError>,
    ) -> Result<Option<P>, JournalError> {
        match page {
            Ok(None) | Err(JournalError::NamespaceRouteMissing)
                if request.source() == precision_journal::NamespaceSource::Observed =>
            {
                Err(DerivedError::MissingNamespace {
                    namespace: request.namespace(),
                }
                .into())
            }
            other => other,
        }
    }

    fn project_listing<T: precision_wire_model::WireValue, P, O, E>(
        owner: &ResourceRunOwner,
        context: &precision_pass_host::PassContext,
        page: P,
        items: impl FnOnce(&P) -> &[T],
        project: impl FnOnce(P, &mut PassBudget<'_>) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut budget = admit_page(items(&page), context)?;
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let projected = match project(page, &mut budget) {
            Ok(ControlFlow::Continue(projected)) => projected,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Ok(ControlFlow::Continue(Err(source))),
        };
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Self::validate_listing(owner)?;
        Ok(ControlFlow::Continue(Ok(projected)))
    }

    fn flatten_operation_projection<O>(
        projected: ControlFlow<(), Result<O, OperationError>>,
    ) -> Result<ControlFlow<(), O>, OperationError> {
        match projected {
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            ControlFlow::Continue(Ok(value)) => Ok(ControlFlow::Continue(value)),
            ControlFlow::Continue(Err(source)) => Err(source),
        }
    }
    /// Refuses a listing whose retention owner no longer holds its publication.
    fn validate_listing(owner: &ResourceRunOwner) -> Result<(), OperationError> {
        owner
            .validate_publication()
            .map_err(PassStop::from)
            .map_err(NativeProducerError::from)?;
        Ok(())
    }
}

impl<S: Store, V: VersionControl> super::super::RequestScope<S, V> {
    /// Projects one metadata window under this request's original authority.
    ///
    /// # Errors
    /// Original journal, admission, deadline, projection or publication refusal.
    pub fn namespace_metadata_page_with<O, E>(
        &self,
        request: &precision_journal::NamespaceMetadataPageRequest,
        project: impl FnOnce(
            &precision_journal::NamespaceMetadataPage<'_, '_, '_, PassContext>,
            &mut PassBudget<'_>,
            &dyn Fn() -> Result<(), JournalError>,
        ) -> Result<ControlFlow<(), O>, E>,
    ) -> Result<ControlFlow<(), Result<O, E>>, OperationError> {
        self.operations.namespace_metadata_page_in(
            request,
            self.root.owner(),
            &self.context,
            project,
        )
    }
}
