#![cfg(test)]

use std::{convert::Infallible, error::Error, fmt::Debug, ops::ControlFlow};

use precision_project_format::{ModelSourceError, SourceDocument};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::SourceModel;

/// Checks the original typed domain cause before consumer delivery with a live sibling.
pub(super) fn assert_domain_cause<Model, Cause>(bytes: &[u8], expected: &Cause)
where
    Model: SourceModel,
    Cause: Error + Debug + PartialEq + 'static,
{
    assert_domain_with::<Model, Cause>(bytes, |actual| assert_eq!(actual, expected));
}

/// Inspects the original typed cause without exporting the source or its live sibling.
pub(super) fn assert_domain_with<Model, Cause>(bytes: &[u8], inspect: impl FnOnce(&Cause))
where
    Model: SourceModel,
    Cause: Error + Debug + 'static,
{
    let bounds = ResourceBounds::default();
    assert_domain_with_resources::<Model, Cause>(bytes, &bounds, inspect);
}

/// Keeps the caller's actual bounds through complete parsing, model refusal and cause inspection.
pub(super) fn assert_domain_with_resources<Model, Cause>(
    bytes: &[u8],
    bounds: &ResourceBounds,
    inspect: impl FnOnce(&Cause),
) -> usize
where
    Model: SourceModel,
    Cause: Error + Debug + 'static,
{
    let memory = ScopedMemory::new(bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut error = document
        .with_model::<Model, Infallible>(&mut |_| panic!("invalid model reached its consumer"))
        .unwrap_err();
    let ModelSourceError::Domain { source } = &mut error else {
        panic!("expected the original domain cause: {error:?}");
    };
    inspect_cause::<Cause>(&*source, inspect);
    let retained = memory.retained_bytes();
    let mut leases = 0;
    let visited = Model::visit_source_failure_diagnostics(source, &mut |lease| {
        leases += 1;
        assert_eq!(memory.retained_bytes(), retained);
        drop(lease);
        assert_eq!(memory.retained_bytes(), retained);
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();
    assert!(visited.is_continue());
    assert!(retained >= 32);
    assert_eq!(retained > 32, leases > 0);
    assert_eq!(memory.retained_bytes(), retained);
    drop(error);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    leases
}

/// Inspects a typed cause while its complete original owner remains live.
pub(super) fn inspect_cause<Cause>(error: &(dyn Error + 'static), inspect: impl FnOnce(&Cause))
where
    Cause: Error + Debug + 'static,
{
    let mut cause = error;
    while cause.downcast_ref::<Cause>().is_none() {
        cause = cause.source().unwrap_or_else(|| {
            panic!(
                "expected original domain cause {}: {error:?}",
                std::any::type_name::<Cause>()
            )
        });
    }
    inspect(cause.downcast_ref::<Cause>().unwrap());
}
