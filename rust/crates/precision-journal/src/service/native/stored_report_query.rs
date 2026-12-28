use std::ops::ControlFlow;

use precision_pass_host::{
    PassBudget, PassContext, PassHost, PassIdentity, PassReport, PassStop, PassTrigger,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

use super::ReportWitness;
use super::cached_analysis::charge_retained;
use super::constants::STORED_REPORT_READ_PASS_NAME;
use super::execution::checked;
use super::native_execution_pass::NativeExecutionPass;
use super::report_identity::report_identity;
use super::resource_declarations::producer_declarations;
use super::{
    NativeRunError, StaticCacheError, StoredReport, StoredReportIdentity, StoredReportRead,
    StoredReportRequest,
};
use crate::Journal;

impl<S: Store> Journal<S> {
    /// Reads the stored static report that answers `request`, running no analysis and taking no store writer.
    ///
    /// The providers, the identity bounds and the no-return witness are those of the analysis that stores the report.
    /// The read runs under its own pass identity.
    /// A nested source stop returns `ControlFlow::Break` without an outcome.
    ///
    /// # Errors
    ///
    /// Host, resource, store or stored payload refusal.
    pub fn read_stored_report(
        &self,
        host: &PassHost,
        context: &PassContext,
        bounds: &ResourceBounds,
        request: StoredReportRequest<'_>,
    ) -> Result<ControlFlow<(), StoredReportRead>, NativeRunError> {
        let pass = NativeExecutionPass::builder()
            .identity(PassIdentity::built_in(STORED_REPORT_READ_PASS_NAME)?)
            .build();
        let mut learned = None;
        let report =
            host.run_with_context(&pass, PassTrigger::Requested, context, |enclosing| {
                let declarations = producer_declarations(
                    request.loaded.declarations(),
                    request.providers.metadata,
                );
                let (producer, producer_context) = enclosing
                    .producer_scope(bounds, &declarations)
                    .map_err(PassStop::from)?;
                let mut budget = PassBudget::new(&producer_context);
                if checked(budget.checkpoint().map(ControlFlow::Continue))?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let read = self.stored_report(request, &mut budget, &mut learned);
                let ControlFlow::Continue(read) = checked(read)? else {
                    return Ok(ControlFlow::Break(()));
                };
                producer.validate_publication()?;
                Ok(ControlFlow::Continue(read))
            })?;
        let read = report.map_continue(PassReport::into_output);
        // Keep only a witness that answered a fully admitted read, after the outer pass has finished.
        if let Some(entry) = learned
            && matches!(
                &read,
                ControlFlow::Continue(
                    StoredReportRead::Read(_)
                        | StoredReportRead::Held
                        | StoredReportRead::Rewritten(_)
                )
            )
        {
            *Self::lock(&self.report_witness) = Some(entry);
        }
        Ok(read)
    }

    fn stored_report(
        &self,
        request: StoredReportRequest<'_>,
        budget: &mut PassBudget<'_>,
        learned: &mut Option<ReportWitness>,
    ) -> Result<ControlFlow<(), StoredReportRead>, PassStop> {
        let (witness, fresh) = self.report_return_witness(request, budget)?;
        *learned = fresh;
        let identified = report_identity(
            request.providers,
            request.loaded,
            request.additional_entries,
            request.minimum_string_characters,
            &budget.context().resources().identity_bounds(),
        )
        .map_err(PassStop::failed)?;
        let identity = match identified {
            Ok((_, identity)) => identity,
            Err(refused) => {
                return Ok(ControlFlow::Continue(StoredReportRead::Unattested(refused)));
            }
        };
        let key = request.snapshot.cache_key(identity, witness);
        let held = request
            .held
            .filter(|held| held.belongs_to(self.instance) && *held.key() == key);
        if let Some(held) = held {
            // The stamp of the row tells that the held report is current, without a read of the report.
            let ControlFlow::Continue(order) = self
                .cached_order(&key, held.content())
                .map_err(StaticCacheError::from)
                .map_err(PassStop::failed)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if order == Some(held.written()) {
                budget.checkpoint()?;
                return Ok(ControlFlow::Continue(StoredReportRead::Held));
            }
        }
        if request.held_only {
            return Ok(ControlFlow::Continue(StoredReportRead::NotHeld));
        }
        let ControlFlow::Continue(cached) = self.read_cached_analysis(&key, budget, |row| {
            let report = if held.is_some_and(|held| held.content() == row.content) {
                None
            } else {
                Some(row.decode_report()?)
            };
            Ok((row.content, row.written, report))
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some((content, written, report)) = cached else {
            return Ok(ControlFlow::Continue(StoredReportRead::Missing));
        };
        let identity = StoredReportIdentity::builder()
            .journal(self.instance)
            .key(key)
            .content(content)
            .written(written)
            .build();
        let Some(report) = report else {
            return Ok(ControlFlow::Continue(StoredReportRead::Rewritten(
                Box::new(identity),
            )));
        };
        let retained_bytes = charge_retained(&report, budget)?;
        budget.checkpoint()?;
        Ok(ControlFlow::Continue(StoredReportRead::Read(Box::new(
            StoredReport::builder()
                .identity(identity)
                .report(std::sync::Arc::new(report))
                .retained_bytes(retained_bytes)
                .build(),
        ))))
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::{Producer, ProducerName, ProducerVersion};
    use precision_pass_host::PassBudget;
    use precision_project_format::{decode_record, encode_record};
    use precision_resource_bounds::ResourceBounds;
    use precision_static_analysis::{
        BasicBlock, ControlFlowEdge, EdgeKind, FunctionCandidate, StaticAnalysis,
    };

    /// The greatest heap a read of a stored report may hold, as a multiple of the decoded report.
    const PEAK_PER_DECODED_BYTE: u64 = 2;
    const FUNCTIONS: u64 = 2000;
    const BLOCKS_PER_FUNCTION: u64 = 8;
    const BLOCK_BYTES: u64 = 16;

    fn report() -> StaticAnalysis {
        let mut references = Vec::new();
        let functions = (0..FUNCTIONS)
            .map(|function| {
                let entry = 0x0040_0000 + function * BLOCKS_PER_FUNCTION * BLOCK_BYTES;
                let blocks = (0..BLOCKS_PER_FUNCTION)
                    .map(|block| {
                        let start = entry + block * BLOCK_BYTES;
                        let edge = ControlFlowEdge::builder()
                            .source(VirtualAddress::new(start + BLOCK_BYTES - 1))
                            .target(VirtualAddress::new(entry))
                            .kind(EdgeKind::Branch)
                            .build();
                        references.push(edge.clone());
                        BasicBlock::builder()
                            .start(VirtualAddress::new(start))
                            .end_exclusive(VirtualAddress::new(start + BLOCK_BYTES))
                            .successors(vec![edge])
                            .build()
                    })
                    .collect();
                FunctionCandidate::builder()
                    .entry(VirtualAddress::new(entry))
                    .evidence(Vec::new())
                    .blocks(blocks)
                    .build()
            })
            .collect();
        StaticAnalysis::builder()
            .functions(functions)
            .references(references)
            .diagnostics(Vec::new())
            .build()
    }

    #[test]
    fn a_stored_report_is_read_within_a_multiple_of_its_decoded_size() {
        let payload = encode_record(&report()).unwrap();
        let mut decoded = None;

        let measured = allocation_counter::measure(|| {
            decoded = Some(decode_record::<StaticAnalysis>(&payload).unwrap());
        });

        let held = u64::try_from(measured.bytes_current).unwrap();
        assert!(held > 0);
        assert!(
            measured.bytes_max <= PEAK_PER_DECODED_BYTE * held,
            "{} bytes held at most for a report of {held} bytes",
            measured.bytes_max
        );
    }

    #[test]
    fn native_reads_charge_the_encoded_report_without_holding_a_second_copy() {
        let (_directory, journal) = crate::derived::test_project();
        let producer = Producer::builder()
            .name(ProducerName::new("cached-report").unwrap())
            .version(ProducerVersion::new("1.0.0").unwrap())
            .build();
        let key = journal
            .cache_key(
                InputIdentity::of_content(b"input"),
                &producer,
                crate::CacheConfiguration::of(b"configuration"),
                InputIdentity::of_content(b"witness"),
            )
            .unwrap()
            .continue_value()
            .unwrap();
        let payload = encode_record(&report()).unwrap();
        assert_eq!(
            journal.cache_result(&key, &payload).unwrap(),
            std::ops::ControlFlow::Continue(crate::CacheWriteOutcome::Stored)
        );
        // Warm the database pages and verify the owned byte interface separately.
        assert_eq!(
            journal
                .cached_result(&key)
                .unwrap()
                .continue_value()
                .unwrap()
                .as_deref(),
            Some(payload.as_slice())
        );
        let encoded = u64::try_from(payload.len()).unwrap();
        drop(payload);
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        let mut decoded = None;
        let measured = allocation_counter::measure(|| {
            decoded = journal
                .read_cached_analysis(&key, &mut budget, |row| row.decode_report())
                .unwrap()
                .continue_value()
                .unwrap();
        });
        assert_eq!(
            u64::try_from(decoded.unwrap().functions.len()).unwrap(),
            FUNCTIONS
        );
        assert_eq!(budget.charged_bytes(), encoded);
        let held = u64::try_from(measured.bytes_current).unwrap();
        assert!(held > 0);
        assert!(
            measured.bytes_max < held + encoded,
            "{measured:?}, encoded {encoded}"
        );
        assert!(
            measured.bytes_max <= PEAK_PER_DECODED_BYTE * held,
            "{measured:?}"
        );
    }
}
