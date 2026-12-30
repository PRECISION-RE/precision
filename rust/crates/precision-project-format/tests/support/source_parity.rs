#![cfg(test)]
use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionMode, HashSink, SourceDocument, emit_scoped,
    encode_identity, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel, WireValue};
use serde::{Serialize, de::DeserializeOwned};
use std::convert::Infallible;
use std::ops::ControlFlow;

pub(super) fn parity<T: SourceModel + DeserializeOwned + Serialize + WireValue>(
    bytes: &[u8],
    modes: &[EmissionMode],
) {
    parity_as::<T, T>(bytes, modes);
}

pub(super) fn parity_as<S: SourceModel, T: DeserializeOwned + Serialize + WireValue>(
    bytes: &[u8],
    modes: &[EmissionMode],
) {
    let owned: T = serde_json::from_slice(bytes).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    assert_projection::<S, _>(&document, &owned, modes);
    assert_eq!(memory.retained_bytes(), 0);
}

pub(super) fn assert_projection<S: SourceModel, T: Serialize + WireValue>(
    document: &SourceDocument<'_, '_, '_, ResourceBounds>,
    owned: &T,
    modes: &[EmissionMode],
) {
    for &mode in modes {
        let expected = match mode {
            EmissionMode::Record => encode_record(owned).unwrap(),
            EmissionMode::Identity => encode_identity(owned).unwrap(),
        };
        let mut expected_hash = HashSink::new();
        emit_scoped(owned, mode, &mut expected_hash).unwrap();
        let expected_hash = expected_hash.finish();
        let mut deliveries = 0;
        assert_eq!(
            document
                .with_model::<S, Infallible>(&mut |value| {
                    deliveries += 1;
                    let mut count = CountSink::default();
                    emit_scoped(value, mode, &mut count).unwrap();
                    assert_eq!(count.count(), expected.len() as u64);
                    let mut hash = HashSink::new();
                    emit_scoped(value, mode, &mut hash).unwrap();
                    assert_eq!(hash.finish(), expected_hash);
                    let mut compare = CompareSink::new(&expected);
                    emit_scoped(value, mode, &mut compare).unwrap();
                    compare.finish().unwrap();
                    let mut output = ByteSink::default();
                    emit_scoped(value, mode, &mut output).unwrap();
                    assert_eq!(output.into_bytes(), expected);
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(deliveries, 1, "each projection must reach the sinks once");
    }
}
