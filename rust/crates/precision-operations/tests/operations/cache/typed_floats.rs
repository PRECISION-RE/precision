use super::support::{artifact, open, parts, rows};
use crate::support::{Workspace, human};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_journal::CacheWriteOutcome;
use precision_operations::StaticCacheOutcome;
use precision_reproducibility::{ProviderDescriptor, ProviderReproducibility};
use precision_resource_bounds::ResourceBounds;
use serde::Serialize;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(untagged)]
enum Threshold {
    Binary32(f32),
    Binary64(f64),
}

impl Threshold {
    fn promoted(self) -> f64 {
        match self {
            Self::Binary32(value) => f64::from(value),
            Self::Binary64(value) => value,
        }
    }
}

#[derive(Debug, bon::Builder)]
struct ThresholdDecoder {
    threshold: Threshold,
    calls: Arc<AtomicUsize>,
}

impl Decoder for ThresholdDecoder {
    fn name(&self) -> &'static str {
        "test::threshold-decoder"
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(
            ProviderDescriptor::compiled(self.name(), "1.0.0", artifact(), &Some([self.threshold]))
                .unwrap(),
        )
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if address.get() == crate::support::code_address() {
            if self.threshold.promoted() > 0.100_000_001 {
                IcedDecoder.decode(&[0xc3], address)
            } else {
                IcedDecoder.decode(&[0xcc], address)
            }
        } else {
            IcedDecoder.decode(bytes, address)
        }
    }
}

#[test]
fn immutable_typed_float_settings_store_separate_native_reports_before_reuse() {
    let workspace = Workspace::new();
    let (path, input) = workspace.write_image("typed-float.exe");
    let mut reports = Vec::new();
    for threshold in [Threshold::Binary32(0.1), Threshold::Binary64(0.1)] {
        let calls = Arc::new(AtomicUsize::new(0));
        let decoder = ThresholdDecoder::builder()
            .threshold(threshold)
            .calls(Arc::clone(&calls))
            .build();
        let operations = open(
            &workspace,
            parts(Arc::new(decoder)),
            ResourceBounds::default(),
        );
        if reports.is_empty() {
            operations
                .load_input(&path, &human("cache-test", "alice"))
                .unwrap()
                .continue_value()
                .expect("input loading must complete");
        }
        let fresh = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            fresh.cache(),
            StaticCacheOutcome::Published {
                outcome: CacheWriteOutcome::Stored,
                ..
            }
        ));
        let execution_count = calls.load(Ordering::SeqCst);
        assert!(execution_count > 0);
        let bytes = precision_project_format::encode_record(fresh.report()).unwrap();
        let hit = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(hit.cache(), StaticCacheOutcome::Hit { .. }));
        assert_eq!(
            precision_project_format::encode_record(hit.report()).unwrap(),
            bytes
        );
        assert_eq!(calls.load(Ordering::SeqCst), execution_count);
        reports.push(bytes);
    }
    assert_ne!(reports[0], reports[1]);
    assert_eq!(rows(&workspace).len(), 2);
}
