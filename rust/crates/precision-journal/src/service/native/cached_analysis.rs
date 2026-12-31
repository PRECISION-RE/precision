use std::ops::ControlFlow;

use precision_pass_host::{PassBudget, PassStop};
use precision_project_format::decode_record;
use precision_static_analysis::{StaticAnalysis, charge_retained_report};
use precision_store::Store;

use super::StaticCacheError;
use crate::service::derived_cache::CachedRow;
use crate::{CacheKey, Journal};

impl<S: Store> Journal<S> {
    /// Both native consumers account for the complete encoded report even while borrowing it.
    pub(super) fn read_cached_analysis<T>(
        &self,
        key: &CacheKey,
        budget: &mut PassBudget<'_>,
        mut read: impl FnMut(CachedRow<'_>) -> Result<T, PassStop>,
    ) -> Result<ControlFlow<(), Option<T>>, PassStop> {
        let ControlFlow::Continue(cached) = self
            .inspect_cached_row(key, |row| {
                budget.charge_payload(row.payload.len())?;
                read(row)
            })
            .map_err(StaticCacheError::from)
            .map_err(PassStop::failed)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let result = cached.transpose()?;
        budget.checkpoint()?;
        Ok(ControlFlow::Continue(result))
    }
}

impl CachedRow<'_> {
    /// Canonical verification and decoding share the store's slice.
    pub(super) fn decode_report(&self) -> Result<StaticAnalysis, PassStop> {
        decode_record(self.payload)
            .map_err(|source| {
                // The refusal carries the two identities only: the reason may quote the stored bytes.
                tracing::warn!(
                    publication = %self.publication,
                    content = %self.content,
                    error = &source as &(dyn std::error::Error + 'static),
                    "a stored report cannot be decoded"
                );
                StaticCacheError::StoredPayload {
                    publication: self.publication,
                    content: self.content,
                    source,
                }
            })
            .map_err(PassStop::failed)
    }
}

/// Charges the retained report to `budget` and returns the bytes it was charged.
pub(super) fn charge_retained(
    report: &StaticAnalysis,
    budget: &mut PassBudget<'_>,
) -> Result<u64, PassStop> {
    let before = budget.charged_bytes();
    charge_retained_report(report, &[], budget)?;
    Ok(budget.charged_bytes().saturating_sub(before))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use precision_binary_model::InputIdentity;
    use precision_claims::{Producer, ProducerName, ProducerVersion};
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    /// The local log of one thread, kept in memory.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_reason_of_a_refused_decoding_is_logged_and_not_carried_by_the_refusal() {
        const QUOTED: &str = "do-not-quote-this-key";
        let (_directory, journal) = crate::derived::test_project();
        let producer = Producer::builder()
            .name(ProducerName::new("refused-report").unwrap())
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
        let payload = format!(r#"{{"{QUOTED}":"private"}}"#);
        assert!(
            journal
                .cache_result(&key, payload.as_bytes())
                .unwrap()
                .is_continue()
        );
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();

        let refused = tracing::subscriber::with_default(subscriber, || {
            journal
                .read_cached_analysis(&key, &mut PassBudget::new(&context), |row| {
                    row.decode_report()
                })
                .unwrap_err()
        });

        assert!(!format!("{refused}").contains(QUOTED), "{refused}");
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("WARN"), "{log}");
        assert!(log.contains(QUOTED), "the decoder's reason: {log}");
        let digest = InputIdentity::of_content(payload.as_bytes()).to_string();
        assert!(log.contains(&digest), "{log}");
    }
}
