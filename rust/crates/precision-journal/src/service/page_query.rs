//! Paged catalogue reads validate the selected source in one committed store snapshot before returning rows.
//!
//! A listing is bound to the revision it started under (summaries and owners) or to the content, family and
//! catalogue incarnation of the one namespace it lists (claims and evidence rows). A page presented under another
//! binding is refused as stale, so no page mixes rows of two states.

use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimId, NamespaceId};
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::Store;
use std::ops::ControlFlow;

use super::analysis_summary::AnalysisSummary;
use super::evidence_kind::EvidenceKind;
use super::journal::Journal;
use super::listing_page::ListingPage;
use super::namespace_evidence::{NamespaceEvidence, NamespaceEvidenceRef};
use super::namespace_summary::NamespaceSummary;
use super::snapshot_read::{
    current_analysis_summary, current_revision, current_summary_and_metadata,
};
use crate::derived::{self, DerivedError, RowKind};
use crate::{AnalysisRevision, JournalError, NamespaceSource};

/// Evidence rows with their ordinals, listed under the binding of their source.
type EvidenceRowsPage = ListingPage<InputIdentity, (usize, NamespaceEvidence)>;

impl<S: Store> Journal<S> {
    /// Revision, selection count and catalogue totals, including current verification outcomes.
    /// A nested source stop returns `ControlFlow::Break` without a summary.
    ///
    /// # Errors
    ///
    /// Store, manifest and catalogue root refusals.
    pub fn analysis_summary(&self) -> Result<ControlFlow<(), AnalysisSummary>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        current_analysis_summary(&reader, &self.bounds, &self.format_version)
    }

    /// The figures of the catalogue, as [`CatalogUsage`](crate::CatalogUsage) defines them.
    ///
    /// Read from the root row, the attestation rows and the headers.
    /// The figures are logical encoded sizes and say nothing of the file the engine keeps.
    /// A nested source stop returns `ControlFlow::Break` without figures.
    ///
    /// # Errors
    ///
    /// Store, root and header refusals, and the checked arithmetic.
    pub fn catalog_usage(&self) -> Result<ControlFlow<(), crate::CatalogUsage>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        derived::measure(&reader, &self.bounds)
    }

    /// Namespace summaries strictly after `after`, at most `limit`, read under `binding` when one is given.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// [`DerivedError::StaleCursor`] when the catalogue moved since `binding` was issued, and store, manifest,
    /// root or header refusals.
    pub fn namespace_summaries_page(
        &self,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<AnalysisRevision, NamespaceSummary>>, JournalError>
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let ControlFlow::Continue((summary, sole)) =
            current_summary_and_metadata(&reader, &self.bounds, &self.format_version)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let revision = summary.revision;
        check_binding(binding.as_ref(), &revision)?;
        let ControlFlow::Continue(headers) =
            derived::header_page(&reader, after, limit, &self.bounds, sole)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut items = Vec::new();
        for (namespace, header, attestation) in headers {
            items.push(NamespaceSummary::of(
                namespace,
                header,
                attestation,
                &self.bounds,
            ));
        }
        Ok(ControlFlow::Continue(ListingPage {
            binding: revision,
            items,
        }))
    }

    /// Claims of one namespace strictly after `after`, at most `limit`, under `binding` when given: the content,
    /// family and catalogue incarnation the page was issued for.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// [`DerivedError::MissingNamespace`] when the catalogue holds no header for `namespace`,
    /// [`DerivedError::NamespaceUnverified`] when its metadata cannot be verified under the pass memory,
    /// [`DerivedError::StaleCursor`] when its content, its family or the catalogue incarnation changed since
    /// `binding` was issued, and store or row refusals.
    pub fn namespace_claims_page(
        &self,
        namespace: NamespaceId,
        binding: Option<InputIdentity>,
        after: Option<ClaimId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<InputIdentity, Claim>>, JournalError> {
        let started = self.clock.now();
        self.namespace_claims_page_with_checkpoint(namespace, binding, after, limit, &mut || {
            self.check_pass_time(started)
        })
    }

    /// Observed claims under the enclosing operation's original cooperative checkpoint.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original checkpoint, missing namespace, source, continuation, resource or backend refusal.
    pub fn namespace_claims_page_with_checkpoint(
        &self,
        namespace: NamespaceId,
        binding: Option<InputIdentity>,
        after: Option<ClaimId>,
        limit: usize,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), ListingPage<InputIdentity, Claim>>, JournalError> {
        let request = derived::PayloadPageRequest::builder()
            .namespace(namespace)
            .source(NamespaceSource::Observed)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        require_namespace_page(
            namespace,
            self.namespace_claims_page_from_with_checkpoint(&request, checkpoint),
        )
    }

    /// Claims from the observed output or independently retained confirmed baseline.
    ///
    /// `None` explicitly reports an unavailable confirmed baseline on a first page.
    /// A continuation for a baseline that became unavailable is stale.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original role, source, index, payload, continuation, resource or backend refusal.
    pub fn namespace_claims_page_from(
        &self,
        request: &crate::PayloadPageRequest<ClaimId>,
    ) -> Result<ControlFlow<(), Option<ListingPage<InputIdentity, Claim>>>, JournalError> {
        let started = self.clock.now();
        self.namespace_claims_page_from_with_checkpoint(request, &mut || {
            self.check_pass_time(started)
        })
    }

    /// Explicit role claims using the original enclosing checkpoint without starting a new deadline.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original checkpoint, role, source, continuation, resource or backend refusal.
    pub fn namespace_claims_page_from_with_checkpoint(
        &self,
        request: &crate::PayloadPageRequest<ClaimId>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<ListingPage<InputIdentity, Claim>>>, JournalError> {
        self.namespace_claims_page_in(request, &ScopedMemory::new(&self.bounds), checkpoint)
    }

    /// Reads and verifies explicit-role claims under the caller's original source account.
    ///
    /// # Errors
    /// Original checkpoint, role, source, continuation, admission or backend refusal.
    pub fn namespace_claims_page_in<A>(
        &self,
        request: &crate::PayloadPageRequest<ClaimId>,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<ListingPage<InputIdentity, Claim>>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        derived::claim_page_from(
            (&reader, &self.partition_witness),
            request,
            memory,
            checkpoint,
        )
    }

    /// Visits one explicit production's claims under the caller's original source account.
    /// The binding is returned only after every accepted claim and the source traversal finish.
    ///
    /// # Errors
    /// Original source, admission, checkpoint or backend failure. A consumer failure stays separate.
    pub fn visit_namespace_claims_page<A, V>(
        &self,
        request: &crate::PayloadPageRequest<ClaimId>,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnMut(&Claim) -> Result<(), V>,
    ) -> Result<ControlFlow<(), Result<Option<InputIdentity>, V>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        V: std::error::Error + 'static,
    {
        if derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        derived::visit_claim_page(
            (&reader, &self.partition_witness),
            request,
            memory,
            checkpoint,
            consume,
        )
    }

    /// Evidence rows of one kind below one namespace, strictly after ordinal `after`, at most `limit`.
    ///
    /// Each row carries its ordinal, which is the cursor of the next page.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// [`DerivedError::MissingNamespace`] when the catalogue holds no header for `namespace`,
    /// [`DerivedError::NamespaceUnverified`] when its metadata cannot be verified under the pass memory,
    /// [`DerivedError::StaleCursor`] when its content, its family or the catalogue incarnation changed since
    /// `binding` was issued, and store or row refusals.
    pub fn namespace_rows_page(
        &self,
        namespace: NamespaceId,
        kind: EvidenceKind,
        binding: Option<InputIdentity>,
        after: Option<usize>,
        limit: usize,
    ) -> Result<ControlFlow<(), EvidenceRowsPage>, JournalError> {
        let started = self.clock.now();
        self.namespace_rows_page_with_checkpoint(
            namespace,
            kind,
            binding,
            after,
            limit,
            &mut || self.check_pass_time(started),
        )
    }

    /// Observed evidence under the enclosing operation's original cooperative checkpoint.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original checkpoint, missing namespace, source, continuation, resource or backend refusal.
    pub fn namespace_rows_page_with_checkpoint(
        &self,
        namespace: NamespaceId,
        kind: EvidenceKind,
        binding: Option<InputIdentity>,
        after: Option<usize>,
        limit: usize,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), EvidenceRowsPage>, JournalError> {
        let request = derived::PayloadPageRequest::builder()
            .namespace(namespace)
            .source(NamespaceSource::Observed)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        require_namespace_page(
            namespace,
            self.namespace_rows_page_from_with_checkpoint(&request, kind, checkpoint),
        )
    }

    /// Evidence payload from an explicit observed or confirmed production role.
    ///
    /// `None` reports an unavailable confirmed baseline without inventing empty evidence.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original role, source, index, ordinal, continuation, resource or backend refusal.
    pub fn namespace_rows_page_from(
        &self,
        request: &crate::PayloadPageRequest<usize>,
        kind: EvidenceKind,
    ) -> Result<ControlFlow<(), Option<EvidenceRowsPage>>, JournalError> {
        let started = self.clock.now();
        self.namespace_rows_page_from_with_checkpoint(request, kind, &mut || {
            self.check_pass_time(started)
        })
    }

    /// Explicit role evidence using the enclosing checkpoint without starting a new deadline.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    /// Original checkpoint, role, source, continuation, resource or backend refusal.
    pub fn namespace_rows_page_from_with_checkpoint(
        &self,
        request: &crate::PayloadPageRequest<usize>,
        kind: EvidenceKind,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<EvidenceRowsPage>>, JournalError> {
        self.namespace_rows_page_in(request, kind, &ScopedMemory::new(&self.bounds), checkpoint)
    }

    /// Reads and verifies explicit-role evidence under the caller's original source account.
    ///
    /// # Errors
    /// Original checkpoint, role, source, ordinal, continuation, admission or backend refusal.
    pub fn namespace_rows_page_in<A>(
        &self,
        request: &crate::PayloadPageRequest<usize>,
        kind: EvidenceKind,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<EvidenceRowsPage>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let read = (&reader, &self.partition_witness);
        let page = match kind {
            EvidenceKind::Read => derived::ordinal_page_from(
                read,
                request,
                RowKind::Read,
                NamespaceEvidence::Read,
                memory,
                checkpoint,
            )?,
            EvidenceKind::Reference => derived::ordinal_page_from(
                read,
                request,
                RowKind::Reference,
                NamespaceEvidence::Reference,
                memory,
                checkpoint,
            )?,
            EvidenceKind::ReturnRead => derived::ordinal_page_from(
                read,
                request,
                RowKind::ReturnRead,
                NamespaceEvidence::ReturnRead,
                memory,
                checkpoint,
            )?,
            EvidenceKind::ReturnQuery => derived::ordinal_page_from(
                read,
                request,
                RowKind::ReturnQuery,
                NamespaceEvidence::ReturnQuery,
                memory,
                checkpoint,
            )?,
            EvidenceKind::Refusal => derived::ordinal_page_from(
                read,
                request,
                RowKind::Refusal,
                NamespaceEvidence::Refusal,
                memory,
                checkpoint,
            )?,
        };
        if page.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(page)
    }

    /// Visits one explicit production's evidence while each row's source capacity is live.
    /// The binding becomes available after the verified traversal completes.
    ///
    /// # Errors
    /// Original source, ordinal, admission, checkpoint or backend refusal. Consumer failures stay separate.
    pub fn visit_namespace_rows_page<A, V>(
        &self,
        request: &crate::PayloadPageRequest<usize>,
        kind: EvidenceKind,
        memory: &ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnMut(usize, NamespaceEvidenceRef<'_>) -> Result<(), V>,
    ) -> Result<ControlFlow<(), Result<Option<InputIdentity>, V>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
        V: std::error::Error + 'static,
    {
        if derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let read = (&reader, &self.partition_witness);
        let page = match kind {
            EvidenceKind::Read => derived::visit_ordinal_page(
                read,
                request,
                RowKind::Read,
                |row| NamespaceEvidenceRef::Read(row),
                memory,
                checkpoint,
                consume,
            ),
            EvidenceKind::Reference => derived::visit_ordinal_page(
                read,
                request,
                RowKind::Reference,
                |row| NamespaceEvidenceRef::Reference(row),
                memory,
                checkpoint,
                consume,
            ),
            EvidenceKind::ReturnRead => derived::visit_ordinal_page(
                read,
                request,
                RowKind::ReturnRead,
                |row| NamespaceEvidenceRef::ReturnRead(row),
                memory,
                checkpoint,
                consume,
            ),
            EvidenceKind::ReturnQuery => derived::visit_ordinal_page(
                read,
                request,
                RowKind::ReturnQuery,
                |row| NamespaceEvidenceRef::ReturnQuery(row),
                memory,
                checkpoint,
                consume,
            ),
            EvidenceKind::Refusal => derived::visit_ordinal_page(
                read,
                request,
                RowKind::Refusal,
                |row| NamespaceEvidenceRef::Refusal(row),
                memory,
                checkpoint,
                consume,
            ),
        }?;
        if matches!(&page, ControlFlow::Continue(Ok(_)))
            && derived::checked_checkpoint(&mut || checkpoint())?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(page)
    }

    /// Namespaces that hold `claim`, strictly after `after`, at most `limit`, read under `binding` when given.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// [`DerivedError::StaleCursor`] when the catalogue moved since `binding` was issued, and store or index refusals.
    pub fn claim_owners_page(
        &self,
        claim: ClaimId,
        binding: Option<AnalysisRevision>,
        after: Option<NamespaceId>,
        limit: usize,
    ) -> Result<ControlFlow<(), ListingPage<AnalysisRevision, NamespaceId>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let ControlFlow::Continue(revision) =
            current_revision(&reader, &self.bounds, &self.format_version)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        check_binding(binding.as_ref(), &revision)?;
        let ControlFlow::Continue(items) =
            derived::owner_page(&reader, claim, after, limit, &self.bounds)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(ListingPage {
            binding: revision,
            items,
        }))
    }
}

/// Names an absent namespace for default pages while preserving every other original refusal.
fn require_namespace_page<P>(
    namespace: NamespaceId,
    page: Result<ControlFlow<(), Option<P>>, JournalError>,
) -> Result<ControlFlow<(), P>, JournalError> {
    match page {
        Ok(ControlFlow::Continue(Some(page))) => Ok(ControlFlow::Continue(page)),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Ok(ControlFlow::Continue(None)) | Err(JournalError::NamespaceRouteMissing) => {
            Err(DerivedError::MissingNamespace { namespace }.into())
        }
        Err(cause) => Err(cause),
    }
}

/// Refuses a page whose binding is not the current one of its listing.
fn check_binding<B: PartialEq>(binding: Option<&B>, current: &B) -> Result<(), JournalError> {
    match binding {
        Some(expected) if expected != current => Err(DerivedError::StaleCursor.into()),
        _ => Ok(()),
    }
}
