//! Provider metadata executes inside the same checked acquisition boundary.
#![forbid(unsafe_code)]
#![cfg(test)]

use precision_wire_model::{
    BufferedConsumption, BufferedSourceError, NodeVisitor, Projection, ProjectionError, SourceNode,
    SourceValue, SourceVisitor, WireValue, acquire_source, project,
};
use std::cell::Cell;
use std::ops::ControlFlow;

#[derive(Debug)]
struct Zero;
impl WireValue for Zero {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Default)]
struct MetadataFault {
    getters: Cell<usize>,
    acquisitions: Cell<usize>,
}
impl SourceValue for MetadataFault {
    fn buffered_consumption(&self) -> BufferedConsumption {
        self.getters.set(self.getters.get() + 1);
        assert_eq!(
            project(&Zero, &mut |_| panic!("zero root has no effect")),
            Err(ProjectionError::ZeroRoot)
        );
        BufferedConsumption::Owned
    }
    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        self.acquisitions.set(self.acquisitions.get() + 1);
        Ok(visitor(SourceNode::Null))
    }
    fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        panic!("acquisition uses its distinct entrance")
    }
}

#[derive(Debug, Default)]
struct PanickingMetadata(Cell<usize>);
impl SourceValue for PanickingMetadata {
    fn buffered_consumption(&self) -> BufferedConsumption {
        self.0.set(self.0.get() + 1);
        panic!("stopped acquisition never calls metadata")
    }
    fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        panic!("unavailable root")
    }
}

#[test]
fn standalone_metadata_fault_remains_first_and_prevents_acquisition_and_effects() {
    let provider = MetadataFault::default();
    let mut effects = 0;
    assert_eq!(
        acquire_source(&provider, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(BufferedSourceError::Protocol(ProjectionError::ZeroRoot))
    );
    assert_eq!(provider.getters.get(), 1);
    assert_eq!(provider.acquisitions.get(), 0);
    assert_eq!(effects, 0);
    assert_eq!(
        project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn existing_parent_fault_stops_before_public_metadata_execution() {
    let provider = PanickingMetadata::default();
    assert_eq!(
        project(&7_u8, &mut |_| {
            assert_eq!(
                project(&Zero, &mut |_| panic!("zero root")),
                Err(ProjectionError::ZeroRoot)
            );
            assert_eq!(
                acquire_source(&provider, &mut |_| panic!("no acquired effect")),
                Err(BufferedSourceError::Protocol(ProjectionError::ZeroRoot))
            );
            ControlFlow::Break(())
        }),
        Err(ProjectionError::ZeroRoot)
    );
    assert_eq!(provider.0.get(), 0);
    assert_eq!(
        project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn metadata_unwind_releases_the_checked_scope_for_fresh_reuse() {
    let provider = PanickingMetadata::default();
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = acquire_source(&provider, &mut |_| panic!("no metadata-unwind effect"));
    }));
    assert!(unwind.is_err());
    assert_eq!(provider.0.get(), 1);
    assert_eq!(
        project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    let mut effects = 0;
    assert_eq!(
        acquire_source(&EmptyObject, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        })
        .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
}

#[derive(Debug)]
struct EmptyObject;
impl precision_wire_model::SourceProvider for EmptyObject {
    fn visit_source_position(
        &self,
        _: precision_wire_model::SourcePosition,
        _: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("empty object has no child");
    }
}
impl precision_wire_model::SourceObjectProvider for EmptyObject {
    fn visit_member_positions(
        &self,
        _: &mut dyn FnMut(
            precision_wire_model::WireText<'_>,
            precision_wire_model::SourcePosition,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
impl SourceValue for EmptyObject {
    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(precision_wire_model::source_object_root(self, visitor))
    }
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
}

#[derive(Debug, bon::Builder)]
struct CallerThenUnit<'scope> {
    source: precision_wire_model::BufferedSource<'scope>,
    effects: &'scope Cell<usize>,
}
impl WireValue for CallerThenUnit<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        assert!(visitor(precision_wire_model::WireNode::Null).is_break());
        let outcome = <() as precision_wire_model::BufferedSourceModel>::with_buffered_source(
            &precision_wire_model::ModelOperation::raw(
                &precision_wire_model::SourceContext::refusing(),
            ),
            self.source,
            &mut |_| {
                self.effects.set(self.effects.get() + 1);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(outcome, Projection::Stopped);
        ControlFlow::Break(())
    }
}

#[test]
fn owned_unit_preserves_an_earlier_typed_stop_without_normalized_delivery() {
    let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
    let context = precision_wire_model::SourceContext::charged(&account);
    let effects = Cell::new(0);
    let outcome = acquire_source(&EmptyObject, &mut |source| {
        let value = CallerThenUnit::builder()
            .source(source)
            .effects(&effects)
            .build();
        let error = precision_wire_model::try_project(&value, &mut |_| {
            Err::<ControlFlow<()>, _>(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "original caller",
            ))
        })
        .unwrap_err();
        let precision_wire_model::ProjectionVisitError::Visitor { source } = error else {
            panic!("original caller");
        };
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(outcome, Projection::Completed);
    assert_eq!(effects.get(), 0);
    assert_eq!(
        acquire_source(&EmptyObject, &mut |source| {
            precision_fixtures::model_projection::project_buffered_model_source::<()>(
                &context,
                source,
                &mut |_| {
                    effects.set(effects.get() + 1);
                    ControlFlow::Continue(())
                },
            )
            .unwrap()
            .into()
        })
        .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects.get(), 1);
}

#[derive(Debug)]
struct CallerThenMetadata<'scope>(&'scope PanickingMetadata);
impl WireValue for CallerThenMetadata<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        assert!(visitor(precision_wire_model::WireNode::Null).is_break());
        assert_eq!(
            acquire_source(self.0, &mut |_| panic!("typed stop prevents acquisition")),
            Ok(Projection::Stopped)
        );
        ControlFlow::Break(())
    }
}

#[test]
fn earlier_typed_caller_failure_prevents_metadata_and_keeps_its_nested_original_source() {
    use std::error::Error;
    let metadata = PanickingMetadata::default();
    let original = String::from_utf8(vec![0xff]).unwrap_err();
    let error = precision_wire_model::try_project(&CallerThenMetadata(&metadata), &mut |_| {
        Err::<ControlFlow<()>, _>(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            original.clone(),
        ))
    })
    .unwrap_err();
    let precision_wire_model::ProjectionVisitError::Visitor { source } = &error else {
        panic!("original caller");
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>(),
        Some(&original)
    );
    assert!(std::ptr::eq(
        error
            .source()
            .unwrap()
            .downcast_ref::<std::io::Error>()
            .unwrap(),
        source
    ));
    assert_eq!(metadata.0.get(), 0);
    let mut effects = 0;
    assert_eq!(
        acquire_source(&EmptyObject, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        })
        .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
}
