use super::support::{artifact, open, parts, rows};
use crate::support::{Workspace, human};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_journal::CacheWriteOutcome;
use precision_operations::StaticCacheOutcome;
use precision_reproducibility::{ProviderDescriptor, ProviderReproducibility};
use precision_resource_bounds::ResourceBounds;
use serde::{Serialize, ser::SerializeMap};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Debug, Clone, Copy)]
enum KeyConfiguration {
    Numeric,
    Literal,
}

impl Serialize for KeyConfiguration {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Numeric => map.serialize_entry(&1.0_f64, &true)?,
            Self::Literal => map.serialize_entry("1.0", &true)?,
        }
        map.end()
    }
}

#[derive(Debug, bon::Builder)]
struct MapKeyDecoder {
    configuration: KeyConfiguration,
    calls: Arc<AtomicUsize>,
}

impl Decoder for MapKeyDecoder {
    fn name(&self) -> &'static str {
        "test::map-key-decoder"
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(
            ProviderDescriptor::compiled(self.name(), "1.0.0", artifact(), &self.configuration)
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
            match self.configuration {
                KeyConfiguration::Numeric => IcedDecoder.decode(&[0xc3], address),
                KeyConfiguration::Literal => IcedDecoder.decode(&[0xcc], address),
            }
        } else {
            IcedDecoder.decode(bytes, address)
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn canonical_map_key_semantics_store_and_reuse_their_own_native_ground_truths() {
    let configurations = [KeyConfiguration::Numeric, KeyConfiguration::Literal];
    let mut ground_truths = Vec::new();
    for configuration in configurations {
        let workspace = Workspace::new();
        let (path, input) = workspace.write_image("map-key.exe");
        let calls = Arc::new(AtomicUsize::new(0));
        let decoder = MapKeyDecoder::builder()
            .configuration(configuration)
            .calls(Arc::clone(&calls))
            .build();
        let operations = open(
            &workspace,
            parts(Arc::new(decoder)),
            ResourceBounds::default(),
        );
        operations
            .load_input(&path, &human("cache-test", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete");
        let report = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        let execution_count = calls.load(Ordering::SeqCst);
        assert!(matches!(
            report.cache(),
            StaticCacheOutcome::Published {
                outcome: CacheWriteOutcome::Stored,
                ..
            }
        ));
        assert!(execution_count > 0);
        eprintln!(
            "ground truth {configuration:?}: decoder calls {execution_count}, {:?}",
            report.cache()
        );
        ground_truths.push(precision_project_format::encode_record(report.report()).unwrap());
    }
    assert_ne!(ground_truths[0], ground_truths[1]);

    let workspace = Workspace::new();
    let (path, input) = workspace.write_image("map-key.exe");
    for (index, configuration) in configurations.into_iter().enumerate() {
        let calls = Arc::new(AtomicUsize::new(0));
        let decoder = MapKeyDecoder::builder()
            .configuration(configuration)
            .calls(Arc::clone(&calls))
            .build();
        let operations = open(
            &workspace,
            parts(Arc::new(decoder)),
            ResourceBounds::default(),
        );
        if index == 0 {
            operations
                .load_input(&path, &human("cache-test", "alice"))
                .unwrap()
                .continue_value()
                .expect("input loading must complete");
        }
        let stored = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        let execution_count = calls.load(Ordering::SeqCst);
        let bytes = precision_project_format::encode_record(stored.report()).unwrap();
        eprintln!(
            "shared configuration {configuration:?}: decoder calls {execution_count}, {:?}, wrong_report={}",
            stored.cache(),
            bytes != ground_truths[index]
        );
        assert!(
            matches!(
                stored.cache(),
                StaticCacheOutcome::Published {
                    outcome: CacheWriteOutcome::Stored,
                    ..
                }
            ),
            "configuration {index}: {:?}, decoder calls {execution_count}",
            stored.cache()
        );
        assert!(execution_count > 0);
        assert_eq!(bytes, ground_truths[index]);
        let hit = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(hit.cache(), StaticCacheOutcome::Hit { .. }));
        assert_eq!(
            precision_project_format::encode_record(hit.report()).unwrap(),
            ground_truths[index]
        );
        assert_eq!(calls.load(Ordering::SeqCst), execution_count);
        eprintln!(
            "reused {configuration:?}: decoder calls {}, {:?}",
            calls.load(Ordering::SeqCst),
            hit.cache()
        );
    }
    assert_eq!(rows(&workspace).len(), 2);
}
