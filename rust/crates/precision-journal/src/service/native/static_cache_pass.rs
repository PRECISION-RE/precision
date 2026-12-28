use crate::{ArbitrationSnapshot, DerivedRecipe, Journal};
use bon::Builder;
use precision_decoder::Decoder;
use precision_msvc::MsvcMetadata;
use precision_pass_host::{Pass, PassBudget, PassContext, PassIdentity, PassStop};
use precision_project_format::encode_record;
use precision_reproducibility::ArtifactIdentity;
use precision_static_analysis::{RecursiveAnalysis, StaticAnalysis};
use precision_store::Store;

use super::cache_eligibility::CacheEligibility;
use super::cached_analysis::charge_retained;
use super::prepared_analysis::PreparedAnalysis;
use super::report_identity::report_identity;
use super::{NativePreparationError, NativeProviders};
use super::{PreparedDisposition, StaticCacheError, StaticCacheOutcome, StoredReportIdentity};

/// Native cache lookup and report preparation under the actual recursive pass identity.
#[derive(Debug, Builder)]
pub(crate) struct StaticCachePass<'a, S: Store> {
    analysis: RecursiveAnalysis<'a>,
    journal: &'a Journal<S>,
    snapshot: &'a ArbitrationSnapshot,
    loaded: &'a precision_loader::HostedInput,
    decoder: &'a dyn Decoder,
    metadata: Option<&'a dyn MsvcMetadata>,
    artifact: Option<&'a ArtifactIdentity>,
    additional_entries: &'a [precision_binary_model::VirtualAddress],
    minimum_string_characters: u32,
    recipe: Option<&'a DerivedRecipe>,
    /// Witness of the `NoReturn` set the analysis consumed, from the value that also feeds the recursive pass.
    no_return_witness: precision_binary_model::InputIdentity,
}

impl<S: Store> StaticCachePass<'_, S> {
    fn finish(
        &self,
        report: StaticAnalysis,
        disposition: PreparedDisposition,
        stored: Option<StoredReportIdentity>,
        retained_bytes: u64,
        budget: &PassBudget<'_>,
    ) -> Result<PreparedAnalysis, PassStop> {
        budget.checkpoint()?;
        if let Some(coverage) = report.incomplete_search(self.loaded.image(), budget)? {
            tracing::warn!(
                input = %self.loaded.image().identity(),
                stopped_at = coverage.stopped_at.get(),
                outside_blocks = coverage.outside_blocks,
                executable_bytes = coverage.executable_bytes,
                "{}. {} of {} file-backed executable bytes are outside recovered blocks. This includes possible data and padding. The number of missing functions is unknown",
                precision_static_analysis::AnalysisDiagnosticKind::RoutineSearchStopped,
                coverage.outside_blocks,
                coverage.executable_bytes,
            );
        }
        Ok(PreparedAnalysis::builder()
            .report(report)
            .disposition(disposition)
            .maybe_stored(stored)
            .retained_bytes(retained_bytes)
            .build())
    }

    fn prepare_key(&self, context: &PassContext) -> Result<CacheEligibility, StaticCacheError> {
        let providers = NativeProviders::builder()
            .decoder(self.decoder)
            .maybe_metadata(self.metadata)
            .maybe_artifact(self.artifact)
            .build();
        let bounds = context.resources().identity_bounds();
        let (attested, identity) = match report_identity(
            providers,
            self.loaded,
            self.additional_entries,
            self.minimum_string_characters,
            &bounds,
        )? {
            Ok(identified) => identified,
            Err(refused) => return Ok(CacheEligibility::Uncached(refused)),
        };
        if let Some(recipe) = self.recipe {
            attested.validate_recipe(
                recipe,
                self.loaded,
                self.additional_entries,
                self.minimum_string_characters,
                &identity,
                &bounds,
            )?;
        }
        Ok(CacheEligibility::Key(Box::new(
            self.snapshot.cache_key(identity, self.no_return_witness),
        )))
    }
}

impl<S: Store> Pass for StaticCachePass<'_, S> {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        super::resource_declarations::producer_declarations(
            self.loaded.declarations(),
            self.metadata,
        )
    }

    type Output = PreparedAnalysis;

    fn identity(&self) -> &PassIdentity {
        self.analysis.identity()
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
        self.run_with_budget(&mut PassBudget::new(context))
    }
}

impl<S: Store> StaticCachePass<'_, S> {
    /// Complete cache preparation under the caller's cumulative budget and deadline.
    pub(crate) fn run_with_budget(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<std::ops::ControlFlow<(), PreparedAnalysis>, PassStop> {
        let context = budget.context();
        context.checkpoint()?;
        let key = match self.prepare_key(context).map_err(PassStop::failed)? {
            CacheEligibility::Key(key) => *key,
            CacheEligibility::Uncached(failure) => {
                if self.recipe.is_some() {
                    return Err(PassStop::failed(NativePreparationError::from(failure)));
                }
                let outcome = StaticCacheOutcome::Uncached {
                    provider: failure.provider,
                    cause: failure.cause,
                };
                let report = self.analysis.run_with_budget(budget)?;
                let retained = charge_retained(&report, budget)?;
                let disposition = PreparedDisposition::Complete(outcome);
                return self
                    .finish(report, disposition, None, retained, budget)
                    .map(std::ops::ControlFlow::Continue);
            }
        };
        let std::ops::ControlFlow::Continue(cached) =
            self.journal.read_cached_analysis(&key, budget, |row| {
                Ok((row.content, row.written, row.decode_report()?))
            })?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if let Some((content, written, report)) = cached {
            let retained = charge_retained(&report, budget)?;
            let witness = key.witness();
            let stored = StoredReportIdentity::builder()
                .journal(self.journal.instance)
                .key(key)
                .content(content)
                .written(written)
                .build();
            return self
                .finish(
                    report,
                    PreparedDisposition::Complete(StaticCacheOutcome::Hit { witness }),
                    Some(stored),
                    retained,
                    budget,
                )
                .map(std::ops::ControlFlow::Continue);
        }
        let report = self.analysis.run_with_budget(budget)?;
        let retained = charge_retained(&report, budget)?;
        let payload = encode_record(&report)
            .map_err(StaticCacheError::Payload)
            .map_err(PassStop::failed)?;
        let payload_length = payload.len();
        budget.charge_payload(payload_length)?;
        self.finish(
            report,
            PreparedDisposition::Publish { key, payload },
            None,
            retained,
            budget,
        )
        .map(std::ops::ControlFlow::Continue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_clock::{Clock, ManualClock};
    use precision_loader::Loader;
    use precision_pass_host::{
        MemoryInFlightRecord, PassFailureKind, PassHost, PassSelection, PassTrigger,
    };
    use precision_resource_bounds::ResourceBounds;
    use precision_store::StoreRead;
    use std::sync::Arc;

    fn loaded_input(
        artifact: &ArtifactIdentity,
        bounds: &ResourceBounds,
    ) -> precision_loader::HostedInput {
        let loader = precision_loader_object::ObjectLoader::attested(artifact.clone()).unwrap();
        let bytes = precision_fixtures::small_image();
        let host = PassHost::builder()
            .bounds(*bounds)
            .selection(PassSelection::normal())
            .record(Arc::new(MemoryInFlightRecord::new()))
            .build();
        let context =
            precision_fixtures::checked_pass_context(bounds, loader.resource_declarations());
        precision_loader::HostedInput::load(&host, &loader, bytes, &context)
            .unwrap()
            .continue_value()
            .expect("the hosted fixture load must complete")
    }

    fn open_journal(
        root: &std::path::Path,
        store_file: &str,
        bounds: ResourceBounds,
    ) -> Journal<precision_store_redb::RedbStore> {
        let opening = ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&opening);
        Journal::open(
            precision_store_redb::RedbStore::open(&root.join(store_file)).unwrap(),
            root,
            bounds,
            &memory,
            &|| Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("journal opening must complete")
    }

    #[derive(Debug, bon::Builder)]
    struct LatePreparation<'a> {
        preparation: &'a StaticCachePass<'a, precision_store_redb::RedbStore>,
        clock: Arc<ManualClock>,
        elapsed: std::time::Duration,
    }

    #[test]
    fn accepted_native_output_keeps_its_actual_mapping_and_issuing_journal() {
        use std::ops::ControlFlow;

        use crate::{JournalError, NativeExecutionRequest, NativeRunError};

        let directory = tempfile::tempdir().unwrap();
        let bounds = ResourceBounds::default();
        let artifact = ArtifactIdentity::new("native-publication-provenance-test").unwrap();
        let decoder = precision_decoder_iced_x86::IcedDecoder::attested(artifact.clone()).unwrap();
        let input = loaded_input(&artifact, &bounds);
        let journal = open_journal(directory.path(), "issuing.redb", bounds);
        let foreign = open_journal(directory.path(), "foreign.redb", bounds);
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .unwrap();
        let providers = NativeProviders::builder()
            .decoder(&decoder)
            .artifact(&artifact)
            .build();
        let declarations =
            super::super::resource_declarations::producer_declarations(input.declarations(), None);
        let host = PassHost::builder()
            .bounds(bounds)
            .selection(PassSelection::normal())
            .record(Arc::new(MemoryInFlightRecord::new()))
            .build();
        let context = precision_fixtures::checked_pass_context(&bounds, declarations);
        let minimum = precision_static_analysis::DEFAULT_MINIMUM_STRING_CHARACTERS;
        let recipe = providers
            .recipe(
                &input,
                Vec::new(),
                minimum,
                context.resources().identity_bounds(),
            )
            .unwrap();
        let mut wrong_recipe = recipe.clone();
        wrong_recipe.mapping =
            precision_binary_model::InputIdentity::of_content(b"unrelated mapping");
        let wrong_capability = journal.register_native_producer(wrong_recipe).unwrap();
        let capability = journal.register_native_producer(recipe).unwrap();
        let run = |capability| {
            journal.run_native_analysis_with(
                &host,
                &context,
                &bounds,
                NativeExecutionRequest::builder()
                    .loaded(&input)
                    .snapshot(&snapshot)
                    .providers(providers)
                    .additional_entries(&[])
                    .minimum_string_characters(minimum)
                    .capability(capability)
                    .build(),
                |_, _| Ok::<_, std::io::Error>(ControlFlow::Continue(())),
            )
        };
        let rows = |journal: &Journal<precision_store_redb::RedbStore>| {
            journal
                .with_store_read_for_tests(precision_fixtures::read_table_rows)
                .unwrap()
        };
        let original_rows = rows(&journal);
        let foreign_rows = rows(&foreign);
        let Err(NativeRunError::Pass(failure)) = run(&wrong_capability) else {
            panic!("an unrelated recipe mapping must be rejected inside the native host");
        };
        let PassFailureKind::Stopped(PassStop::Failed(source)) = failure.kind() else {
            panic!("expected the hosted recipe refusal");
        };
        assert!(matches!(
            source.downcast_ref::<StaticCacheError>(),
            Some(StaticCacheError::Native(
                NativePreparationError::RecipeInput { field: "mapping" }
            ))
        ));
        let (accepted, ()) = run(&capability).unwrap().continue_value().unwrap();
        assert!(matches!(
            foreign.publish_accepted_native_analysis(accepted),
            Err(JournalError::NativeSnapshotMismatch)
        ));
        assert_eq!(rows(&journal), original_rows);
        assert_eq!(rows(&foreign), foreign_rows);
    }

    fn identity_from_another_journal(
        directory: &std::path::Path,
        bounds: ResourceBounds,
        published: &StoredReportIdentity,
    ) -> StoredReportIdentity {
        let other = open_journal(directory, "other.redb", bounds);
        StoredReportIdentity::builder()
            .journal(other.instance)
            .key(published.key().clone())
            .content(published.content())
            .written(published.written())
            .build()
    }

    fn spoil_payload_without_changing_stamp(
        journal: &Journal<precision_store_redb::RedbStore>,
        published: &StoredReportIdentity,
    ) {
        use crate::constants::CACHE_RESULTS_TABLE;
        use precision_store::StoreWriter;

        let namespace =
            precision_project_format::encode_record(published.key().identity()).unwrap();
        let mut writer = journal.writer_for_mutation().unwrap();
        writer.put(CACHE_RESULTS_TABLE, &namespace, b"{}").unwrap();
        writer.commit().unwrap();
    }

    fn replace_at_same_order(
        journal: &Journal<precision_store_redb::RedbStore>,
        published: &StoredReportIdentity,
    ) {
        // Removing the newest entry permits the next writer to reuse its order.
        // A held report must match the new digest too, even with the same key and order.
        let crate::JournalError::Cache(crate::CacheError::ContentMismatch {
            publication,
            content,
        }) = journal.cached_result(published.key()).unwrap_err()
        else {
            panic!("expected a changed payload")
        };
        assert_eq!(
            journal
                .discard_cached_result(publication, content)
                .unwrap()
                .continue_value(),
            Some(true)
        );
        assert!(
            journal
                .cache_result(published.key(), b"[]")
                .unwrap()
                .is_continue()
        );
        let (written, content) = journal
            .inspect_cached_row(published.key(), |row| (row.written, row.content))
            .unwrap()
            .continue_value()
            .unwrap()
            .unwrap();
        assert_eq!(written, published.written());
        assert_ne!(content, published.content());
    }

    fn publish_held_fixture(
        journal: &Journal<precision_store_redb::RedbStore>,
        host: &PassHost,
        context: &PassContext,
        bounds: &ResourceBounds,
        request: super::super::StoredReportRequest<'_>,
    ) -> StoredReportIdentity {
        let (accepted, ()) = journal
            .run_native_analysis_with(
                host,
                context,
                bounds,
                crate::NativeExecutionRequest::builder()
                    .loaded(request.loaded)
                    .snapshot(request.snapshot)
                    .providers(request.providers)
                    .additional_entries(request.additional_entries)
                    .minimum_string_characters(request.minimum_string_characters)
                    .build(),
                |_, _| Ok::<_, std::io::Error>(std::ops::ControlFlow::Continue(())),
            )
            .unwrap()
            .continue_value()
            .unwrap();
        journal
            .publish_accepted_native_analysis(accepted)
            .unwrap()
            .continue_value()
            .unwrap()
            .stored
            .expect("the published report is stored")
    }

    fn witness_charge(
        journal: &Journal<precision_store_redb::RedbStore>,
        request: super::super::StoredReportRequest<'_>,
        context: &PassContext,
    ) -> u64 {
        let mut budget = PassBudget::new(context);
        let (witness, _) = journal.report_return_witness(request, &mut budget).unwrap();
        assert_eq!(witness, request.held.unwrap().key().witness());
        budget.charged_bytes()
    }

    #[test]
    fn a_held_report_that_is_current_answers_without_a_read_of_the_stored_bytes() {
        use super::super::{StoredReportRead, StoredReportRequest};

        let directory = tempfile::tempdir().unwrap();
        let bounds = ResourceBounds::default();
        let artifact = ArtifactIdentity::new("held-report-test").unwrap();
        let decoder = precision_decoder_iced_x86::IcedDecoder::attested(artifact.clone()).unwrap();
        let input = loaded_input(&artifact, &bounds);
        let journal = open_journal(directory.path(), "held.redb", bounds);
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .unwrap();
        let providers = NativeProviders::builder()
            .decoder(&decoder)
            .artifact(&artifact)
            .build();
        let declarations =
            super::super::resource_declarations::producer_declarations(input.declarations(), None);
        let host = PassHost::builder()
            .bounds(bounds)
            .selection(PassSelection::normal())
            .record(Arc::new(MemoryInFlightRecord::new()))
            .build();
        let context = || precision_fixtures::checked_pass_context(&bounds, declarations.clone());
        let minimum = precision_static_analysis::DEFAULT_MINIMUM_STRING_CHARACTERS;
        let request = |held, held_only| {
            StoredReportRequest::builder()
                .loaded(&input)
                .snapshot(&snapshot)
                .providers(providers)
                .additional_entries(&[])
                .minimum_string_characters(minimum)
                .maybe_held(held)
                .held_only(held_only)
                .build()
        };
        let published =
            publish_held_fixture(&journal, &host, &context(), &bounds, request(None, false));
        let read = |held, held_only| {
            journal
                .read_stored_report(&host, &context(), &bounds, request(held, held_only))
                .map(|read| read.continue_value().expect("the read completes"))
        };
        let charge = |held| witness_charge(&journal, request(Some(held), true), &context());
        let cold = charge(&published);
        assert!(cold > 0);
        let Ok(StoredReportRead::Read(stored)) = read(None, false) else {
            panic!("the published report is read");
        };
        assert_eq!(stored.identity, published);
        assert_eq!(charge(&published), 0, "no second fact resolution");
        // The same key and local write order from another journal cannot stand for this row.
        let foreign = identity_from_another_journal(directory.path(), bounds, &published);
        assert_eq!(charge(&foreign), cold);
        assert!(matches!(
            read(Some(&foreign), true),
            Ok(StoredReportRead::NotHeld)
        ));
        assert!(matches!(
            read(Some(&foreign), false),
            Ok(StoredReportRead::Read(_))
        ));

        // The payload is spoiled under its stamp, so that only a read of it can tell.
        spoil_payload_without_changing_stamp(&journal, &published);

        assert!(matches!(
            read(Some(&published), false),
            Ok(StoredReportRead::Held)
        ));
        assert!(matches!(
            read(Some(&published), true),
            Ok(StoredReportRead::Held)
        ));
        assert!(matches!(read(None, true), Ok(StoredReportRead::NotHeld)));
        assert!(read(None, false).is_err(), "a spoiled report is refused");

        replace_at_same_order(&journal, &published);
        assert!(matches!(
            read(Some(&published), true),
            Ok(StoredReportRead::NotHeld)
        ));
        assert!(read(Some(&published), false).is_err());
    }

    impl Pass for LatePreparation<'_> {
        type Output = PreparedAnalysis;

        fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
            self.preparation.resource_declarations()
        }

        fn identity(&self) -> &PassIdentity {
            self.preparation.identity()
        }

        fn run(
            &self,
            context: &PassContext,
        ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
            let std::ops::ControlFlow::Continue(prepared) = self.preparation.run(context)? else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            assert!(matches!(
                prepared.disposition,
                PreparedDisposition::Publish { .. }
            ));
            self.clock.advance(self.elapsed);
            Ok(std::ops::ControlFlow::Continue(prepared))
        }
    }

    #[test]
    fn successful_native_preparation_returned_late_has_no_journal_publication() {
        let directory = tempfile::tempdir().unwrap();
        let bounds = ResourceBounds::builder().pass_time_budget_ms(500).build();
        let clock = Arc::new(ManualClock::new());
        let artifact = ArtifactIdentity::new("trusted-complete-test-composition-late").unwrap();
        let decoder = precision_decoder_iced_x86::IcedDecoder::attested(artifact.clone()).unwrap();
        let input = loaded_input(&artifact, &bounds);
        let journal = open_journal(directory.path(), "late.redb", bounds);
        let std::ops::ControlFlow::Continue(snapshot) = journal.arbitration_snapshot().unwrap()
        else {
            panic!("snapshot stopped");
        };
        let analysis = RecursiveAnalysis::builder()
            .identity(
                PassIdentity::built_in(precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME)
                    .unwrap(),
            )
            .decoder(&decoder)
            .image(input.image())
            .bytes(input.bytes())
            .additional_entries(&[])
            .minimum_string_characters(4)
            .build();
        let preparation = StaticCachePass::builder()
            .analysis(analysis)
            .journal(&journal)
            .snapshot(&snapshot)
            .loaded(&input)
            .decoder(&decoder)
            .artifact(&artifact)
            .additional_entries(&[])
            .minimum_string_characters(4)
            .no_return_witness(precision_binary_model::InputIdentity::of_content(
                b"no-return-witness",
            ))
            .build();
        let CacheEligibility::Key(key) = preparation
            .prepare_key(&precision_fixtures::checked_pass_context_with_deadline(
                &bounds,
                preparation.resource_declarations(),
                precision_pass_host::Deadline::starting_with(
                    Arc::clone(&clock) as Arc<dyn Clock>,
                    bounds.pass_time_budget(),
                ),
            ))
            .unwrap()
        else {
            panic!("trusted test composition must be cacheable")
        };
        let host = PassHost::builder()
            .bounds(bounds)
            .selection(PassSelection::normal())
            .record(std::sync::Arc::new(MemoryInFlightRecord::new()))
            .clock(Arc::clone(&clock) as Arc<dyn Clock>)
            .build();
        let failure = host
            .run(
                &LatePreparation::builder()
                    .preparation(&preparation)
                    .clock(Arc::clone(&clock))
                    .elapsed(bounds.pass_time_budget())
                    .build(),
                PassTrigger::Requested,
            )
            .unwrap_err();
        assert!(matches!(
            failure.kind(),
            PassFailureKind::BudgetExceeded { .. }
        ));
        assert!(
            journal
                .cached_result(&key)
                .unwrap()
                .continue_value()
                .expect("cache read must complete")
                .is_none()
        );
        drop(journal);
        let store =
            precision_store_redb::RedbStore::open(&directory.path().join("late.redb")).unwrap();
        assert_eq!(
            store
                .read()
                .unwrap()
                .scan_from(crate::constants::CACHE_RESULTS_TABLE, &[], 1)
                .unwrap(),
            Vec::<precision_store::KeyValue>::new()
        );
    }

    /// Runs `preparation` in its own producer scope and stores the report it prepares.
    fn publish_cached<S: precision_store::Store>(
        journal: &Journal<S>,
        preparation: &StaticCachePass<'_, S>,
        bounds: &ResourceBounds,
    ) {
        let parent =
            precision_fixtures::checked_pass_context(bounds, preparation.resource_declarations());
        let (owner, context) = parent
            .producer_scope(bounds, &preparation.resource_declarations())
            .unwrap();
        let prepared = preparation
            .run(&context)
            .unwrap()
            .continue_value()
            .expect("cache preparation must complete");
        super::super::report_publication::publish_report(
            journal,
            prepared.disposition,
            &crate::PublicationResources::builder()
                .producer(&owner)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("cache publication must complete");
    }

    fn check_cached_accounting<S: precision_store::Store>(
        preparation: &StaticCachePass<'_, S>,
        bounds: &ResourceBounds,
        payload: &[u8],
    ) {
        let read =
            precision_fixtures::checked_pass_context(bounds, preparation.resource_declarations());
        let mut accounting = PassBudget::new(&read);
        let result = preparation
            .run_with_budget(&mut accounting)
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(
            accounting.charged_bytes(),
            u64::try_from(payload.len()).unwrap() + result.retained_bytes,
        );
    }

    #[test]
    fn fresh_and_cached_preparation_cannot_reset_prior_caller_memory() {
        for cached in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let bounds = ResourceBounds::default();
            let artifact = ArtifactIdentity::new("shared-cache-budget-test").unwrap();
            let decoder =
                precision_decoder_iced_x86::IcedDecoder::attested(artifact.clone()).unwrap();
            let input = loaded_input(&artifact, &bounds);
            let journal = open_journal(directory.path(), "budget.redb", bounds);
            let std::ops::ControlFlow::Continue(snapshot) = journal.arbitration_snapshot().unwrap()
            else {
                panic!("snapshot stopped");
            };
            let analysis = RecursiveAnalysis::builder()
                .identity(
                    PassIdentity::built_in(precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME)
                        .unwrap(),
                )
                .decoder(&decoder)
                .image(input.image())
                .bytes(input.bytes())
                .build();
            let preparation = StaticCachePass::builder()
                .analysis(analysis)
                .journal(&journal)
                .snapshot(&snapshot)
                .loaded(&input)
                .decoder(&decoder)
                .artifact(&artifact)
                .additional_entries(&[])
                .minimum_string_characters(
                    precision_static_analysis::DEFAULT_MINIMUM_STRING_CHARACTERS,
                )
                .no_return_witness(precision_binary_model::InputIdentity::of_content(
                    b"no-return-witness",
                ))
                .build();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                preparation.resource_declarations(),
            );
            let CacheEligibility::Key(key) = preparation.prepare_key(&context).unwrap() else {
                panic!("trusted test composition must be cacheable")
            };
            if cached {
                publish_cached(&journal, &preparation, &bounds);
            }
            let before = journal
                .cached_result(&key)
                .unwrap()
                .continue_value()
                .expect("cache read must complete");
            assert_eq!(before.is_some(), cached);
            if let Some(payload) = &before {
                check_cached_accounting(&preparation, &bounds, payload);
            }
            let mut budget = PassBudget::new(&context);
            budget
                .charge_payload(
                    usize::try_from(
                        bounds.limit(precision_resource_bounds::ResourceBound::PassMemory),
                    )
                    .unwrap(),
                )
                .unwrap();
            assert!(matches!(
                preparation.run_with_budget(&mut budget),
                Err(PassStop::Bound(_))
            ));
            assert_eq!(
                journal
                    .cached_result(&key)
                    .unwrap()
                    .continue_value()
                    .expect("cache read must complete"),
                before
            );
            assert!(matches!(preparation.run(&context), Err(PassStop::Bound(_))));
            let healthy_context = precision_fixtures::checked_pass_context(
                &bounds,
                preparation.resource_declarations(),
            );
            let healthy = preparation
                .run(&healthy_context)
                .unwrap()
                .continue_value()
                .expect("healthy cache preparation must complete");
            match (cached, healthy.disposition) {
                (false, PreparedDisposition::Publish { .. })
                | (true, PreparedDisposition::Complete(StaticCacheOutcome::Hit { .. })) => {}
                _ => panic!("healthy preparation must preserve its actual cache disposition"),
            }
        }
    }
}
