#![cfg(test)]

use std::{convert::Infallible, ops::ControlFlow};

use precision_project_format::{ModelSourceError, SourceDocument};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

/// Checks single delivery, caller refusal and original unwind with a live admitted sibling.
pub(super) fn assert_delivery<Model: SourceModel>(bytes: &[u8], unwind_message: &'static str) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut calls = 0;
    assert_eq!(
        document
            .with_model::<Model, Infallible>(&mut |_| {
                calls += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32);
    let error = document
        .with_model::<Model, std::io::Error>(&mut |_| {
            Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
        })
        .unwrap_err();
    assert!(matches!(error, ModelSourceError::Visitor { source }
        if source.kind() == std::io::ErrorKind::WouldBlock));
    assert_eq!(memory.retained_bytes(), 32);
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document
            .with_model::<Model, Infallible>(&mut |_| std::panic::panic_any(unwind_message));
    }));
    let payload = unwind.expect_err("the original visitor panic must propagate");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&unwind_message));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
