use super::snapshot_read::revision_of;
use crate::derived::{
    CatalogNamespace, CatalogWrite, DerivedCatalog, NamespaceEvidenceMemo, WriteIntent, advance,
    baseline_is_lost, canonical_parts, exclude_changed, exclude_unjustified_cycles,
    hold_over_bound, prepare_candidate_catalogue, read_catalog_view, read_catalog_view_in,
    with_catalog_changes, with_catalog_changes_in,
};
use crate::tables::{last_sequence, read_entities, read_manifest};
use crate::{
    AnalysisRevision, DerivedError, DerivedNamespace, DerivedRecipe, Journal, JournalError,
    NamespaceState, PendingCause, ProducerCapability, PublicationOutcome,
};
use precision_claims::{
    Claim, Element, EvidenceClass, FactKey, FactValue, NamespaceId, ReadCertificate, SourceClass,
};
use precision_clock::Clock;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceAdmission, ResourceBound};
use precision_store::{Store, StoreRead, StoreWriter};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::sync::Arc;

/// Claims of a native scope with the reads and the qualification that justify them.
pub(super) struct NativeCandidate {
    pub(super) claims: Vec<Claim>,
    pub(super) reads: crate::AdmittedReadCertificate,
    pub(super) qualification: precision_static_analysis::NativeQualification,
}

/// Cache entry offered with a publication.
type CachePayload<'cache> = (&'cache crate::CacheKey, &'cache [u8]);

/// Outcome of a publication and of the cache entry it offered.
type NativePublication = (PublicationOutcome, Option<crate::CacheWriteOutcome>);

/// Stored project content that one publication decides against.
struct PublicationBase {
    manifest: precision_project_format::ProjectManifest,
    entities: Vec<precision_project_format::EntityFile>,
    catalog: DerivedCatalog,
    revision: AnalysisRevision,
}

/// Facts that one native publication checks again before each of its effects.
struct NativePublicationRun<'run, 'resources> {
    started: std::time::Instant,
    recipe: &'run DerivedRecipe,
    resources: &'run crate::PublicationResources<'resources>,
    certificate: precision_pass_host::PassContext,
}

impl NativePublicationRun<'_, '_> {
    /// Refuses a run whose recipe bounds or certificate stopped holding.
    fn validate(&self) -> Result<(), JournalError> {
        self.resources.validate(self.recipe)?;
        self.check_certificate()
    }

    fn check_certificate(&self) -> Result<(), JournalError> {
        Ok(self
            .certificate
            .checkpoint()
            .map_err(crate::DerivedError::from)?)
    }
}

/// Refuses a cache key that names another recipe, another catalogue or another read of the return facts.
fn require_cache_key(
    key: &crate::CacheKey,
    capability: &ProducerCapability,
    origin: super::native::NativePublicationOrigin<'_>,
    current: AnalysisRevision,
) -> Result<(), DerivedError> {
    if key.identity() != &capability.recipe.identity {
        return Err(crate::DerivedOutputError::CacheIdentityMismatch.into());
    }
    if key.incarnation() != current.incarnation {
        return Err(crate::DerivedOutputError::CacheIncarnationMismatch {
            expected: current.incarnation,
            actual: key.incarnation(),
        }
        .into());
    }
    let expected = origin.return_witness();
    let actual = key.witness();
    if actual != expected {
        return Err(crate::DerivedOutputError::CacheWitnessMismatch { expected, actual }.into());
    }
    Ok(())
}

/// Runs the checks in order, each one yielding to a stopped projection before its own refusal.
fn run_checks(
    checks: &[&dyn Fn() -> Result<(), JournalError>],
) -> Result<ControlFlow<()>, JournalError> {
    for check in checks {
        let checked = check();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
    }
    Ok(ControlFlow::Continue(()))
}

#[cfg(any(test, feature = "test-support"))]
#[bon::bon]
impl<S: Store> Journal<S> {
    /// Offers a fixture candidate and optional cache bytes to the normal writer.
    ///
    /// # Errors
    ///
    /// Original writer refusal.
    #[doc(hidden)]
    #[builder]
    pub fn publish_native_candidate_fixture(
        &self,
        capability: &ProducerCapability,
        expected: AnalysisRevision,
        claims: Vec<Claim>,
        reads: crate::AdmittedReadCertificate,
        qualification: precision_static_analysis::NativeQualification,
        resources: &crate::PublicationResources<'_>,
        cache: Option<(&crate::CacheKey, &[u8])>,
    ) -> Result<ControlFlow<(), (PublicationOutcome, Option<crate::CacheWriteOutcome>)>, JournalError>
    {
        let origin = super::native::NativePublicationOrigin::Fixture(expected);
        let candidate = NativeCandidate {
            claims,
            reads,
            qualification,
        };
        self.publish_native_candidate(capability, origin, candidate, resources, cache)
    }
}

impl<S: Store> Journal<S> {
    /// Excludes each selected current scope that the operations did not validate before reconstruction.
    ///
    /// Original material remains available to historical queries. A scope named in `validated` keeps its current state
    /// only while the store is still at `validated_at`, the revision the validation read. The check is made inside the
    /// writer that applies the flip: when the store moved since, the validation describes another view, so no scope
    /// is trusted and every selected current scope is excluded. A no-op preserves the view without reading unrelated
    /// canonical entities.
    /// A nested source stop returns `ControlFlow::Break` before publication.
    ///
    /// # Errors
    /// Catalog admission, revision exhaustion, storage or uncertain commit refusal.
    pub fn require_selected_reconstruction(
        &self,
        validated: &std::collections::BTreeSet<NamespaceId>,
        validated_at: AnalysisRevision,
        context: &precision_pass_host::PassContext,
    ) -> Result<ControlFlow<(), PublicationOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = ScopedMemory::new(context);
        let checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _turn = Self::lock(&self.sequencer);
        let writer = self.writer_for_mutation()?;
        let reader = self.read_before_mutation(&writer)?;
        let manifest = read_manifest(&reader, &self.bounds, &self.format_version);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let manifest = manifest?;
        // A no-op needs the states and retention measures, even when an unrelated
        // namespace has item rows too large to materialize. A real write needs the
        // original certificate and claim closure from this same committed reader.
        let headers = crate::derived::header_only_parts();
        let canonical = canonical_parts(&manifest, None, &self.bounds);
        let mut headers_only = true;
        let (before, mut after) = loop {
            let plan: &crate::derived::PlanParts<'_> =
                if headers_only { &headers } else { &canonical };
            let ControlFlow::Continue(read) = read_catalog_view_in(
                &reader,
                plan,
                manifest.selected_analysis_set(),
                &self.bounds,
                &memory,
                &checkpoint,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let current = read.revision(last_sequence(&reader, &self.bounds)?);
            let before = read.catalog;
            let trusted = (current == validated_at).then_some(validated);
            if headers_only && trusted.is_none() {
                tracing::warn!(
                    ?validated_at,
                    ?current,
                    "the store moved since the selected output was validated. Every selected output requires reconstruction"
                );
            }
            let mut after = reconstruction_candidate(&manifest, &before, trusted);
            hold_over_bound(&mut after, &self.bounds, None);
            if headers_only {
                preserve_unselected_editions(&manifest, &before, &mut after);
            }
            if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if after == before {
                return Ok(ControlFlow::Continue(PublicationOutcome::Unchanged {
                    revision: current,
                }));
            }
            if !headers_only {
                break (before, after);
            }
            headers_only = false;
        };
        drop(reader);
        let entities = read_entities(&writer, &self.bounds)?;
        exclude_changed(&manifest, &entities, &mut after, &self.bounds)?;
        preserve_unselected_editions(&manifest, &before, &mut after);
        tracing::debug!(
            phase = "attestation and unchanged check",
            "candidate publication phase entered"
        );
        advance(&mut after)?;
        let outcome = with_catalog_changes_in(
            writer,
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(&self.bounds)
                .admission(context)
                .intent(WriteIntent::mandatory())
                .build(),
            &memory,
            &mut || checkpoint(),
            |writer| commit_pending_state(writer, &manifest, &after, &self.bounds, &checkpoint),
        )?;
        Ok(match outcome {
            ControlFlow::Break(()) => ControlFlow::Break(()),
            ControlFlow::Continue(result) => result,
        })
    }

    /// Grants application-owned native authority for one complete attested recipe.
    ///
    /// This capability is server state and has no request deserializer.
    ///
    /// # Errors
    /// Inconsistent recipe or actual configured admission refusal.
    pub fn register_native_producer(
        &self,
        recipe: DerivedRecipe,
    ) -> Result<ProducerCapability, JournalError> {
        if recipe.identity.input() != &recipe.request.input {
            return Err(
                crate::DerivedError::from(crate::DerivedOutputError::RecipeInput {
                    expected: *recipe.identity.input(),
                    actual: recipe.request.input,
                })
                .into(),
            );
        }
        if recipe.identity.producer().name() != recipe.request.producer.name() {
            return Err(
                crate::DerivedError::from(crate::DerivedOutputError::RecipeProducer {
                    expected: recipe.identity.producer().clone(),
                    actual: recipe.request.producer.clone(),
                })
                .into(),
            );
        }
        if recipe.scope
            != [precision_claims::NativeReference::output_scope(
                recipe.request.input,
            )]
        {
            return Err(
                crate::DerivedError::from(crate::DerivedOutputError::RecipeScope {
                    expected: precision_claims::NativeReference::output_scope(recipe.request.input),
                    actual: recipe.scope.clone(),
                })
                .into(),
            );
        }
        recipe.namespace()?;
        Ok(ProducerCapability { recipe })
    }

    /// Offers fixture parts directly to the same native writer used after hosting.
    ///
    /// Failed or refused execution never calls this complete-replacement boundary.
    /// A nested source stop returns `ControlFlow::Break` before publication.
    ///
    /// # Errors
    /// Actual capability, certificate, resource, store or uncertain-commit refusal.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn publish_namespace_fixture(
        &self,
        capability: &ProducerCapability,
        expected: AnalysisRevision,
        claims: Vec<Claim>,
        reads: crate::AdmittedReadCertificate,
        qualification: precision_static_analysis::NativeQualification,
        resources: &crate::PublicationResources<'_>,
    ) -> Result<ControlFlow<(), PublicationOutcome>, JournalError> {
        let origin = super::native::NativePublicationOrigin::Fixture(expected);
        let candidate = NativeCandidate {
            claims,
            reads,
            qualification,
        };
        self.publish_native_candidate(capability, origin, candidate, resources, None)
            .map(|flow| flow.map_continue(|(publication, _)| publication))
    }

    /// Publishes a qualified native scope and its optional cache payload together.
    /// A nested source stop returns `ControlFlow::Break` before publication.
    ///
    /// # Errors
    /// Actual candidate, cache, resource, store or uncertain-commit refusal.
    #[tracing::instrument(level = "info", skip_all, err)]
    pub(super) fn publish_native_candidate(
        &self,
        capability: &ProducerCapability,
        origin: super::native::NativePublicationOrigin<'_>,
        candidate: NativeCandidate,
        resources: &crate::PublicationResources<'_>,
        cache: Option<CachePayload<'_>>,
    ) -> Result<ControlFlow<(), NativePublication>, JournalError> {
        let NativeCandidate {
            claims,
            reads,
            qualification,
        } = candidate;
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        origin.validate(self.instance, resources)?;
        let expected = origin.revision();
        let started = self.clock.now();
        let _turn = Self::lock(&self.sequencer);
        let writer = self.writer_for_mutation()?;
        resources.validate(&capability.recipe)?;
        let (reads, certificate) = reads.into_parts();
        resources.validate_certificate_context(&certificate)?;
        let run = NativePublicationRun {
            started,
            recipe: &capability.recipe,
            resources,
            certificate,
        };
        let namespace = capability.recipe.namespace()?;
        let ControlFlow::Continue(base) = self.publication_base(&writer, Some(namespace))? else {
            return Ok(ControlFlow::Break(()));
        };
        let before = &base.catalog;
        if expected != base.revision {
            let cache_outcome = cache.map(|_| crate::CacheWriteOutcome::CandidateViewChanged {
                current: base.revision,
            });
            return Ok(ControlFlow::Continue((
                PublicationOutcome::Stale {
                    revision: base.revision,
                },
                cache_outcome,
            )));
        }
        if let Some((key, _)) = cache {
            require_cache_key(key, capability, origin, base.revision)?;
        }
        before.require_metadata_verified(namespace)?;
        validate_outputs(capability, &claims, &reads, &qualification, &self.bounds)?;
        tracing::debug!(
            phase = "catalogue resolution",
            "candidate publication phase entered"
        );
        let resolution =
            crate::derived::resolve_catalog(&base.manifest, &base.entities, before, &self.bounds)?;
        tracing::debug!(
            phase = "catalogue resolution",
            "candidate publication phase completed"
        );
        check_certificate(&reads, &base.manifest, &resolution, before, namespace)?;
        validate_continuations(&qualification, &resolution)?;
        let candidate = current_namespace(capability, expected, claims, reads, qualification);
        crate::derived::charge_publication(resources, &candidate, &resolution)?;
        let memory = ScopedMemory::new(resources);
        let mut check_execution = || self.check_native_execution(&run);
        tracing::debug!(
            phase = "candidate preparation",
            "candidate publication phase entered"
        );
        let ControlFlow::Continue((candidate, _candidate_measures, _candidate_header)) =
            prepare_candidate_catalogue(namespace, candidate, &memory, &mut check_execution)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "candidate preparation",
            "candidate publication phase completed"
        );
        let ControlFlow::Continue(after) =
            self.successor_catalogue(&writer, &base, namespace, candidate, &mut check_execution)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.stage_native_successor(writer, &run, &base, (namespace, after), cache, &memory)
    }

    fn check_native_execution(
        &self,
        run: &NativePublicationRun<'_, '_>,
    ) -> Result<(), JournalError> {
        self.check_pass_time(run.started)?;
        run.resources.validate_execution()?;
        Ok(())
    }

    /// Keep the candidate reservations live while deciding whether the cache alone changes.
    fn stage_native_successor(
        &self,
        writer: S::Writer,
        run: &NativePublicationRun<'_, '_>,
        base: &PublicationBase,
        (namespace, mut after): (NamespaceId, DerivedCatalog),
        cache: Option<CachePayload<'_>>,
        memory: &ScopedMemory<'_, crate::PublicationResources<'_>>,
    ) -> Result<ControlFlow<(), NativePublication>, JournalError> {
        let resources = run.resources;
        let before = &base.catalog;
        resources
            .check(ResourceBound::PassMemory, 0)
            .map_err(crate::DerivedError::from)?;
        let attestation = resources.attestation(run.recipe)?;
        let metadata_unchanged = if publishes_nothing(before, &after, namespace) {
            let ControlFlow::Continue(matches) = crate::derived::observed_attestation_matches(
                &writer,
                namespace,
                &attestation,
                resources,
                &mut || self.check_native_execution(run),
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            matches
        } else {
            false
        };
        tracing::debug!(
            phase = "attestation and unchanged check",
            metadata_unchanged,
            "candidate publication phase completed"
        );
        if metadata_unchanged {
            return self.commit_cache_alone(writer, run, base.revision, cache);
        }
        advance(&mut after)?;
        tracing::debug!(
            phase = "catalogue write",
            "candidate publication phase entered"
        );
        let ControlFlow::Continue(outcome) = with_catalog_changes_in(
            writer,
            CatalogWrite::builder()
                .before(before)
                .after(&after)
                .bounds(&self.bounds)
                .admission(resources)
                .intent(WriteIntent::optional())
                .publication((namespace, &attestation))
                .build(),
            memory,
            &mut || {
                // The catalogue write observes a stopped projection at its own next step.
                run_checks(&[
                    &|| self.check_pass_time(run.started),
                    &|| run.check_certificate(),
                    &|| Ok(resources.validate_execution()?),
                ])
                .map(|_| ())
            },
            |writer| self.commit_native(writer, run, (&base.manifest, &after), namespace, cache),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(outcome)
    }

    /// Reads the manifest, the entities and the catalogue that `writer` would change.
    ///
    /// The catalogue loads the parts that canonical selection needs, and those of `candidate`.
    /// A nested source stop returns `ControlFlow::Break`.
    fn publication_base(
        &self,
        writer: &S::Writer,
        candidate: Option<NamespaceId>,
    ) -> Result<ControlFlow<(), PublicationBase>, JournalError> {
        let reader = self.read_before_mutation(writer)?;
        let manifest = read_manifest(&reader, &self.bounds, &self.format_version)?;
        let entities = read_entities(&reader, &self.bounds)?;
        let ControlFlow::Continue(read) = read_catalog_view(
            &reader,
            &canonical_parts(&manifest, candidate, &self.bounds),
            manifest.selected_analysis_set(),
            &self.bounds,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let revision = read.revision(last_sequence(&reader, &self.bounds)?);
        let catalog = read.catalog;
        Ok(ControlFlow::Continue(PublicationBase {
            manifest,
            entities,
            catalog,
            revision,
        }))
    }

    /// The catalogue `base` becomes with `candidate`, after retention bounds, cycles and changed inputs.
    fn successor_catalogue(
        &self,
        writer: &S::Writer,
        base: &PublicationBase,
        namespace: NamespaceId,
        candidate: CatalogNamespace,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), DerivedCatalog>, JournalError> {
        let previous_held = base.catalog.namespaces.get(&namespace);
        let ControlFlow::Continue((held, _)) = publication_entry(
            writer,
            namespace,
            candidate,
            previous_held,
            &self.bounds,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut after = base.catalog.clone();
        after.namespaces.insert(namespace, held);
        hold_over_bound(&mut after, &self.bounds, Some(namespace));
        if exclude_unjustified_cycles(
            &base.manifest,
            &mut after,
            Some(writer),
            &self.bounds,
            Arc::clone(&self.clock),
        )?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        exclude_changed(&base.manifest, &base.entities, &mut after, &self.bounds)?;
        Ok(ControlFlow::Continue(after))
    }

    /// Commits the cache entry of a publication that leaves the catalogue at `revision`.
    fn commit_cache_alone(
        &self,
        mut writer: S::Writer,
        run: &NativePublicationRun<'_, '_>,
        revision: AnalysisRevision,
        cache: Option<CachePayload<'_>>,
    ) -> Result<ControlFlow<(), NativePublication>, JournalError> {
        run.validate()?;
        let ControlFlow::Continue(cache_outcome) =
            self.stage_cache(&mut writer, cache, run.resources)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        run.validate()?;
        if matches!(cache_outcome, Some(crate::CacheWriteOutcome::Stored)) {
            writer
                .commit()
                .map_err(|source| JournalError::CommitUncertain {
                    sequence: None,
                    source,
                })?;
        }
        Ok(ControlFlow::Continue((
            PublicationOutcome::Unchanged { revision },
            cache_outcome,
        )))
    }

    /// Stages the cache entry beside the written catalogue, checks the run a last time and commits both.
    fn commit_native(
        &self,
        mut writer: S::Writer,
        run: &NativePublicationRun<'_, '_>,
        (manifest, after): (&precision_project_format::ProjectManifest, &DerivedCatalog),
        namespace: NamespaceId,
        cache: Option<CachePayload<'_>>,
    ) -> Result<ControlFlow<(), NativePublication>, JournalError> {
        tracing::debug!(
            phase = "cache staging",
            "candidate publication phase entered"
        );
        let ControlFlow::Continue(cache_outcome) =
            self.stage_cache(&mut writer, cache, run.resources)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "cache staging",
            "candidate publication phase completed"
        );
        tracing::debug!(
            phase = "revision and final validation",
            "candidate publication phase entered"
        );
        let revision = last_sequence(&writer, &self.bounds).and_then(|sequence| {
            revision_of(manifest, after, sequence, &self.bounds).map_err(JournalError::from)
        });
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let revision = revision?;
        if run_checks(&[
            &|| self.check_pass_time(run.started),
            &|| Ok(run.resources.validate(run.recipe)?),
            &|| run.check_certificate(),
        ])?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        tracing::debug!(
            phase = "revision and final validation",
            "candidate publication phase completed"
        );
        tracing::debug!(phase = "commit", "candidate publication phase entered");
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        tracing::debug!(phase = "commit", "candidate publication phase completed");
        let excluded = after
            .namespaces
            .get(&namespace)
            .is_some_and(|held| *held.state() != NamespaceState::Current);
        let publication = if excluded {
            PublicationOutcome::Excluded { revision }
        } else {
            PublicationOutcome::Stored { revision }
        };
        Ok(ControlFlow::Continue((publication, cache_outcome)))
    }

    /// Stages the cache payload of a publication, when it brings one.
    fn stage_cache(
        &self,
        writer: &mut S::Writer,
        cache: Option<CachePayload<'_>>,
        resources: &crate::PublicationResources<'_>,
    ) -> Result<ControlFlow<(), Option<crate::CacheWriteOutcome>>, JournalError> {
        let Some((key, payload)) = cache else {
            return Ok(ControlFlow::Continue(None));
        };
        Ok(super::derived_cache::stage_cache_result(
            writer,
            key,
            payload,
            &self.bounds,
            Some(resources),
        )?
        .map_continue(Some))
    }

    /// Checks the original time budget of the operation that started at `started`.
    pub(super) fn check_pass_time(&self, started: std::time::Instant) -> Result<(), JournalError> {
        super::pass_time::check(&self.bounds, self.clock.as_ref(), started)
    }

    /// Excludes an owned scope before an independently observable invocation begins.
    /// A nested source stop returns `ControlFlow::Break` before publication.
    ///
    /// # Errors
    /// Stale views return an outcome; store, admission and commit errors remain typed.
    pub fn producer_pending(
        &self,
        capability: &ProducerCapability,
        expected: AnalysisRevision,
        cause: PendingCause,
    ) -> Result<ControlFlow<(), PublicationOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let started = self.clock.now();
        let _turn = Self::lock(&self.sequencer);
        let writer = self.writer_for_mutation()?;
        let ControlFlow::Continue(base) = self.publication_base(&writer, None)? else {
            return Ok(ControlFlow::Break(()));
        };
        let PublicationBase {
            manifest,
            entities,
            catalog: before,
            revision: current,
        } = base;
        if current != expected {
            return Ok(ControlFlow::Continue(PublicationOutcome::Stale {
                revision: current,
            }));
        }
        let mut after = before.clone();
        let namespace = capability.recipe.namespace()?;
        before.require_metadata_verified(namespace)?;
        // The producer of the header that exists, else the one of the capability that will create it.
        let producer = before
            .namespaces
            .get(&namespace)
            .map_or(capability.recipe.identity.producer(), |held| {
                held.recipe().identity.producer()
            });
        crate::derived::admit_cause(&cause, namespace, producer, &before)?;
        // A header that exists only moves its state slot, which the reserve covers; a new header is optional growth.
        let intent = if before.namespaces.contains_key(&namespace) {
            WriteIntent::mandatory()
        } else {
            WriteIntent::optional()
        };
        let memory = ScopedMemory::new(&self.bounds);
        let mut _candidate_reservations = None;
        if let Some(held) = after.namespaces.get_mut(&namespace) {
            held.set_state(NamespaceState::Pending { cause });
        } else {
            let held = DerivedNamespace::builder()
                .recipe(capability.recipe.clone())
                .claims(Vec::new())
                .reads(ReadCertificate::new(Vec::new()))
                .state(NamespaceState::Pending { cause })
                .build();
            let ControlFlow::Continue((held, measures, header)) =
                prepare_candidate_catalogue(namespace, held, &memory, &mut || {
                    self.check_pass_time(started)
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            _candidate_reservations = Some((measures, header));
            after.namespaces.insert(namespace, held);
        }
        hold_over_bound(&mut after, &self.bounds, None);
        exclude_changed(&manifest, &entities, &mut after, &self.bounds)?;
        if after == before {
            return Ok(ControlFlow::Continue(PublicationOutcome::Unchanged {
                revision: current,
            }));
        }
        advance(&mut after)?;
        let outcome = with_catalog_changes_in(
            writer,
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(&self.bounds)
                .admission(&self.bounds)
                .intent(intent)
                .build(),
            &memory,
            &mut || self.check_pass_time(started),
            |writer| {
                commit_pending_state(writer, &manifest, &after, &self.bounds, &|| {
                    self.check_pass_time(started)
                })
            },
        )?;
        Ok(match outcome {
            ControlFlow::Break(()) => ControlFlow::Break(()),
            ControlFlow::Continue(result) => result,
        })
    }
}

/// The current namespace a producer offers, with its claims in identifier order and each only once.
fn current_namespace(
    capability: &ProducerCapability,
    read_revision: AnalysisRevision,
    mut claims: Vec<Claim>,
    reads: ReadCertificate,
    qualification: precision_static_analysis::NativeQualification,
) -> DerivedNamespace {
    claims.sort_by_key(Claim::id);
    claims.dedup();
    DerivedNamespace::builder()
        .recipe(capability.recipe.clone())
        .claims(claims)
        .reads(reads)
        .qualification(qualification)
        .read_revision(read_revision)
        .state(NamespaceState::Current)
        .build()
}

/// Commit the new revision only after the final checkpoint of the validating pass.
fn commit_pending_state(
    writer: impl StoreWriter,
    manifest: &precision_project_format::ProjectManifest,
    after: &DerivedCatalog,
    bounds: &precision_resource_bounds::ResourceBounds,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), PublicationOutcome>, JournalError> {
    let revision = last_sequence(&writer, bounds).and_then(|sequence| {
        revision_of(manifest, after, sequence, bounds).map_err(JournalError::from)
    });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let revision = revision?;
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    writer
        .commit()
        .map_err(|source| JournalError::CommitUncertain {
            sequence: None,
            source,
        })?;
    tracing::info!(?revision, "pending analysis state committed");
    Ok(ControlFlow::Continue(PublicationOutcome::Stored {
        revision,
    }))
}

/// A retention hold removes an oversized edition from support while dependencies
/// are checked. Do not write that hold to an unrelated, unverified edition. Even
/// a state-only write to that edition would first have to validate its item rows.
fn preserve_unselected_editions(
    manifest: &precision_project_format::ProjectManifest,
    before: &DerivedCatalog,
    after: &mut DerivedCatalog,
) {
    for outcome in &before.unverified {
        let namespace = outcome.namespace;
        if manifest
            .selected_analysis()
            .binary_search_by_key(&namespace, |entry| entry.namespace)
            .is_err()
            && let Some(state) = before.state(namespace)
            && let Some(edition) = after.namespaces.get_mut(&namespace)
            && matches!(
                edition.state(),
                NamespaceState::Pending {
                    cause: PendingCause::RetentionBound { .. }
                }
            )
        {
            edition.set_state(state.clone());
        }
    }
}

/// Keep a successful validation only if the writer still sees the revision it checked.
fn reconstruction_candidate(
    manifest: &precision_project_format::ProjectManifest,
    before: &DerivedCatalog,
    trusted: Option<&std::collections::BTreeSet<NamespaceId>>,
) -> DerivedCatalog {
    let mut after = before.clone();
    for selection in manifest.selected_analysis() {
        if trusted.is_some_and(|valid| valid.contains(&selection.namespace)) {
            continue;
        }
        if let Some(held) = after.namespaces.get_mut(&selection.namespace)
            && *held.state() == NamespaceState::Current
        {
            held.set_state(NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired,
            });
        }
    }
    after
}

/// Refuses a read certificate whose observations differ from what the view resolves now.
fn check_certificate(
    reads: &ReadCertificate,
    manifest: &precision_project_format::ProjectManifest,
    resolution: &precision_claims::Resolution,
    before: &crate::DerivedCatalog,
    namespace: NamespaceId,
) -> Result<(), JournalError> {
    for observation in reads.observations() {
        if crate::derived::observe(observation.selector(), manifest, resolution, before)?
            != *observation
        {
            return Err(crate::DerivedError::Certificate { namespace }.into());
        }
    }
    Ok(())
}

/// Whether `candidate` carries the semantic recipe, claims, reads and qualification `previous` already holds.
///
/// Compared by the header: the digest of the item rows and the mapping, which a held namespace the catalogue left in
/// the store offers as well as a loaded one, so no part of it is loaded for the comparison.
pub(super) fn keeps_content(previous: &CatalogNamespace, candidate: &CatalogNamespace) -> bool {
    previous.read_revision().is_some()
        && previous.recipe().semantic() == candidate.recipe().semantic()
        && previous.content_digest() == candidate.content_digest()
        && previous.header().mapping == candidate.header().mapping
}

/// The catalogue entry a publication writes for `candidate`: the read revision and evidence it keeps from `previous`,
/// the drift it is pending for and the baseline it lacks; and whether it carries the content `previous` already holds.
///
/// # Errors
///
/// The refusals of the entry encoding, of the stored reads and of the baseline.
fn publication_entry(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    mut held: CatalogNamespace,
    previous: Option<&CatalogNamespace>,
    bounds: &precision_resource_bounds::ResourceBounds,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), (CatalogNamespace, bool)>, JournalError> {
    let same_content = previous.is_some_and(|previous| keeps_content(previous, &held));
    if let Some(previous) = previous
        && same_content
        && keeps_read_revision(previous.state())
    {
        held.header.read_revision = previous.read_revision();
    }
    held.header.evidence = candidate_evidence(namespace, &held, previous, same_content)?;
    // Drift is an output that differs under unchanged inputs; changed inputs make the output the new baseline.
    let inputs_unchanged = match previous {
        Some(_) => {
            let ControlFlow::Continue(unchanged) =
                unchanged_inputs(reader, namespace, &held, bounds, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            unchanged
        }
        None => None,
    };
    apply_drift(
        namespace,
        &mut held,
        previous,
        inputs_unchanged.unwrap_or(false),
    );
    let unavailable = inputs_unchanged.is_none()
        && previous.is_some_and(|previous| previous.read_revision().is_some());
    apply_baseline_loss(reader, namespace, &mut held, unavailable)?;
    Ok(ControlFlow::Continue((held, same_content)))
}

/// Whether `after` is `before`: the same namespaces, each equal, the one named `target` equal by its header when `before`
/// left its parts in the store.
fn publishes_nothing(before: &DerivedCatalog, after: &DerivedCatalog, target: NamespaceId) -> bool {
    before.incarnation == after.incarnation
        && before.revision == after.revision
        && before.namespaces.len() == after.namespaces.len()
        && before.namespaces.iter().zip(&after.namespaces).all(
            |((held, previous), (named, next))| {
                held == named
                    && if *held == target && previous.claims.loaded().is_none() {
                        previous.header() == next.header()
                    } else {
                        previous == next
                    }
            },
        )
}

/// Whether the reads of `candidate` are the reads `previous` holds, the rows of a held namespace compared in the
/// store a row at a time.
///
/// # Errors
///
/// The refusals of the stored rows.
fn unchanged_inputs(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    candidate: &CatalogNamespace,
    bounds: &precision_resource_bounds::ResourceBounds,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
    let Some(reads) = candidate.reads.loaded() else {
        return Err(crate::DerivedError::ItemsNotLoaded {
            namespace,
            part: "reads",
        }
        .into());
    };
    crate::derived::stored_reads_equal(reader, namespace, reads, bounds, checkpoint)
}

/// Applies the drift rule to the stored namespace: an output that differs under unchanged inputs is pending drift.
fn apply_drift(
    namespace: NamespaceId,
    held: &mut CatalogNamespace,
    previous: Option<&CatalogNamespace>,
    inputs_unchanged: bool,
) {
    let Some(previous) = previous else {
        return;
    };
    let Some(confirmed) = previous.confirmed_content_digest() else {
        return;
    };
    if let Some(cause) =
        crate::derived::drift_cause(confirmed, held.content_digest(), inputs_unchanged)
    {
        tracing::warn!(
            namespace = ?namespace,
            "observed native output differs from the confirmed output under unchanged inputs; confirmation required"
        );
        held.set_confirmed_content_digest(confirmed);
        held.set_state(NamespaceState::Pending { cause });
    }
}

/// Retains the output of a namespace that has no trusted confirmed baseline as a candidate outside current support.
///
/// The output is never taken for the baseline: it stays pending, bound to its own content digest, until an
/// attributed confirmation of that candidate establishes a baseline.
fn apply_baseline_loss(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    held: &mut CatalogNamespace,
    unavailable: bool,
) -> Result<(), JournalError> {
    if unavailable || baseline_is_lost(reader, namespace)? {
        held.header.confirmed_content_digest = None;
        // A published native namespace is qualified, so its header always carries the evidence memo.
        let evidence = held
            .evidence()
            .ok_or(crate::DerivedError::EvidenceMemoInconsistent { namespace })?
            .address();
        tracing::warn!(
            namespace = ?namespace,
            "no confirmed baseline exists for the published native output; confirmation required"
        );
        held.set_state(NamespaceState::Pending {
            cause: PendingCause::BaselineUnavailable {
                candidate: held.content_digest(),
                evidence,
            },
        });
    }
    Ok(())
}

/// Evidence memo of a candidate: the previous memo when its content is unchanged, otherwise computed once.
pub(super) fn candidate_evidence(
    namespace: NamespaceId,
    candidate: &CatalogNamespace,
    previous: Option<&CatalogNamespace>,
    same_content: bool,
) -> Result<Option<NamespaceEvidenceMemo>, JournalError> {
    let (Some(reads), Some(Some(qualification))) =
        (candidate.reads.loaded(), candidate.qualification.loaded())
    else {
        return Ok(None);
    };
    match previous {
        Some(previous) if same_content && previous.evidence().is_some() => Ok(previous.evidence()),
        _ => NamespaceEvidenceMemo::of(namespace, reads, qualification).map(Some),
    }
}

fn validate_outputs(
    capability: &ProducerCapability,
    claims: &[Claim],
    reads: &ReadCertificate,
    qualification: &precision_static_analysis::NativeQualification,
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<(), crate::DerivedError> {
    if qualification.mapping() != capability.recipe.mapping {
        return Err(crate::DerivedOutputError::QualificationMapping {
            expected: capability.recipe.mapping,
            actual: qualification.mapping(),
        }
        .into());
    }
    for query in qualification.return_queries() {
        let selector = query.selector();
        if !reads
            .observations()
            .iter()
            .any(|observation| observation.selector() == selector)
        {
            return Err(crate::DerivedOutputError::MissingNativeRead {
                selector: selector.clone(),
            }
            .into());
        }
    }
    let observed_facts: BTreeSet<FactKey> = reads
        .observations()
        .iter()
        .filter_map(|observation| match observation.selector() {
            precision_claims::ReadSelector::Fact { fact } => Some(*fact),
            _ => None,
        })
        .collect();
    let mut references_by_source = BTreeMap::new();
    for reference in qualification.references() {
        if reference.input() == capability.recipe.request.input && !reference.bytes().is_empty() {
            references_by_source
                .entry(reference.source())
                .or_insert_with(Vec::new)
                .push(reference);
        }
    }
    let mut values_by_element: BTreeMap<Element, Vec<&FactValue>> = BTreeMap::new();
    for claim in claims {
        values_by_element
            .entry(claim.content().element())
            .or_default()
            .push(claim.content().value());
    }
    for claim in claims {
        let content = claim.content();
        validate_claim_authority(capability, claim)?;
        content.admit_dependencies(bounds).map_err(|source| {
            crate::DerivedError::ClaimAdmission {
                claim: claim.id(),
                source,
            }
        })?;
        for fact in content.dependencies() {
            if !observed_facts.contains(fact) {
                return Err(crate::DerivedOutputError::MissingDependencyRead {
                    claim: claim.id(),
                    fact: *fact,
                }
                .into());
            }
        }
        let witnessed = content.element().address().is_some_and(|address| {
            references_by_source
                .get(&address)
                .is_some_and(|references| {
                    references.iter().any(|reference| {
                        reference
                            .values()
                            .iter()
                            .any(|value| value == content.value())
                    })
                })
        });
        if !witnessed {
            return Err(
                crate::DerivedOutputError::MissingReferenceWitness { claim: claim.id() }.into(),
            );
        }
    }
    for reference in qualification.references() {
        let claimed = values_by_element.get(&Element::new(reference.input(), reference.source()));
        for value in reference.values() {
            if !claimed.is_some_and(|values| values.contains(&&value)) {
                return Err(crate::DerivedOutputError::MissingReferenceClaim {
                    input: reference.input(),
                    instruction: reference.source(),
                    target: reference.target(),
                    kind: reference.kind(),
                    fact_kind: value.kind(),
                }
                .into());
            }
        }
    }
    Ok(())
}

/// Whether a content-equal publication keeps the original read revision of a namespace in `state`.
///
/// Current, reconstructing, invoking, drifted and baseline-unavailable sources retain their accepted view when their
/// content is unchanged.
fn keeps_read_revision(state: &NamespaceState) -> bool {
    matches!(
        state,
        NamespaceState::Current
            | NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired
                    | PendingCause::Invoking
                    | PendingCause::Drift { .. }
                    | PendingCause::BaselineUnavailable { .. },
            }
    )
}

fn validate_continuations(
    qualification: &precision_static_analysis::NativeQualification,
    resolution: &precision_claims::Resolution,
) -> Result<(), crate::DerivedError> {
    for query in qualification.return_queries() {
        let expected_suppressed = match query.selector() {
            precision_claims::ReadSelector::Fact { fact } => resolution
                .fact(fact)
                .is_some_and(|resolved| resolved.value().proves_no_return()),
            _ => false,
        };
        if expected_suppressed != query.suppressed() {
            return Err(crate::DerivedOutputError::NativeContinuation {
                selector: query.selector().clone(),
                expected_suppressed,
                actual_suppressed: query.suppressed(),
            }
            .into());
        }
    }
    Ok(())
}

fn validate_claim_authority(
    capability: &ProducerCapability,
    claim: &Claim,
) -> Result<(), crate::DerivedError> {
    use crate::DerivedOutputError;
    let content = claim.content();
    if content.source() != SourceClass::BinaryDerivedProof {
        return Err(DerivedOutputError::ClaimSource {
            claim: claim.id(),
            actual: content.source(),
        }
        .into());
    }
    if content.evidence() != EvidenceClass::Exact {
        return Err(DerivedOutputError::ClaimEvidence {
            claim: claim.id(),
            actual: content.evidence(),
        }
        .into());
    }
    if content.producer() != &capability.recipe.request.producer {
        return Err(DerivedOutputError::ClaimProducer {
            claim: claim.id(),
            expected: capability.recipe.request.producer.clone(),
            actual: content.producer().clone(),
        }
        .into());
    }
    if content.element().input() != Some(capability.recipe.request.input) {
        return Err(DerivedOutputError::ClaimInput {
            claim: claim.id(),
            expected: capability.recipe.request.input,
            actual: content.element().input(),
        }
        .into());
    }
    if !capability
        .recipe
        .scope
        .iter()
        .any(|scope| scope.contains(content.fact()))
    {
        return Err(DerivedOutputError::ClaimScope {
            claim: claim.id(),
            fact: content.fact(),
        }
        .into());
    }
    if !matches!(
        content.value(),
        FactValue::CallTargets { .. } | FactValue::CrossReferences { .. }
    ) {
        return Err(DerivedOutputError::ClaimKind {
            claim: claim.id(),
            kind: content.value().kind(),
        }
        .into());
    }
    Ok(())
}

/// Closes all canonical-induced withdrawals inside their actual shared writer.
pub(super) fn reconcile_canonical<W: StoreWriter, T>(
    writer: W,
    bounds: &precision_resource_bounds::ResourceBounds,
    clock: Arc<dyn Clock>,
    supported: &precision_project_format::FormatVersion,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    complete: impl FnOnce(W) -> Result<ControlFlow<(), T>, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reader = &writer;
    let manifest = read_manifest(reader, bounds, supported)?;
    let plan = canonical_parts(&manifest, None, bounds);
    let ControlFlow::Continue(read) =
        read_catalog_view(reader, &plan, manifest.selected_analysis_set(), bounds)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let before = read.catalog;
    let entities = read_entities(reader, bounds)?;
    let mut after = before.clone();
    hold_over_bound(&mut after, bounds, None);
    if exclude_unjustified_cycles(&manifest, &mut after, Some(reader), bounds, clock)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    exclude_changed(&manifest, &entities, &mut after, bounds)?;
    if after != before {
        advance(&mut after)?;
        let outcome = with_catalog_changes(
            writer,
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(bounds)
                .admission(bounds)
                .intent(WriteIntent::mandatory())
                .build(),
            checkpoint,
            complete,
        )?;
        return Ok(match outcome {
            ControlFlow::Break(()) => ControlFlow::Break(()),
            ControlFlow::Continue(result) => result,
        });
    }
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let completed = complete(writer);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    completed
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_store::Store;

    #[test]
    fn reconciliation_checkpoint_stop_prevents_completion_and_commit() {
        let (_directory, journal) = crate::derived::test_project();
        let before = precision_fixtures::read_table_rows(&journal.store.read().unwrap());
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let stopped = reconcile_canonical(
                journal.store.write().unwrap(),
                &journal.bounds,
                Arc::clone(&journal.clock),
                &journal.format_version,
                &mut || {
                    assert_eq!(capture.capture(), Ok(true));
                    Ok(())
                },
                |_writer| -> Result<ControlFlow<(), ()>, JournalError> {
                    panic!("completion after the first stop")
                },
            )
            .unwrap();
            assert!(stopped.is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        assert_eq!(
            precision_fixtures::read_table_rows(&journal.store.read().unwrap()),
            before
        );
    }

    #[test]
    fn reconciliation_completion_stop_drops_the_writer() {
        let (_directory, journal) = crate::derived::test_project();
        let before = precision_fixtures::read_table_rows(&journal.store.read().unwrap());
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let stopped = reconcile_canonical(
                journal.store.write().unwrap(),
                &journal.bounds,
                Arc::clone(&journal.clock),
                &journal.format_version,
                &mut || Ok(()),
                |_writer| {
                    assert_eq!(capture.capture(), Ok(true));
                    Ok::<_, JournalError>(ControlFlow::<(), ()>::Break(()))
                },
            )
            .unwrap();
            assert!(stopped.is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        assert_eq!(
            precision_fixtures::read_table_rows(&journal.store.read().unwrap()),
            before
        );
    }
}
