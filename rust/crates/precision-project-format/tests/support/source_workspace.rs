#![cfg(test)]

use std::ops::ControlFlow;

use precision_project_format::{
    CompareSink, CountSink, EmissionError, EmissionMode, SourceDocument, emit_scoped,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

/// Separates admitted fixed workspace from the original source-allocation ceiling.
pub(super) fn assert_bounded_source_with_workspace<Model: SourceModel>(
    bytes: &[u8],
    expected: &[u8],
    pass_memory_bytes: u64,
    heap_bytes: u64,
    sibling_bytes: u64,
    receipt_label: &str,
) {
    assert!(bytes.len() as u64 > pass_memory_bytes);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(pass_memory_bytes)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(sibling_bytes).unwrap();
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                document
                    .with_model::<Model, EmissionError>(&mut |value| {
                        let mut count = CountSink::default();
                        emit_scoped(value, mode, &mut count)?;
                        assert_eq!(count.count(), expected.len() as u64);
                        let mut compared = CompareSink::new(expected);
                        emit_scoped(value, mode, &mut compared)?;
                        compared.finish().unwrap();
                        Ok(ControlFlow::Continue(()))
                    })
                    .unwrap(),
                Projection::Completed,
            );
        }
    });
    assert!(
        measured.bytes_max <= heap_bytes - sibling_bytes,
        "{measured:?}"
    );
    eprintln!(
        "{receipt_label}_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
    assert_eq!(memory.retained_bytes(), sibling_bytes);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
