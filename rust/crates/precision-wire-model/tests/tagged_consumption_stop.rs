//! Input-ordered tag acquisition preserves a live earlier caller stop.
#![forbid(unsafe_code)]
#![cfg(test)]

use precision_fixtures::ResumeCallback;
use precision_wire_model::{
    BufferedSourceError, ProjectionError, SourceNode, SourceObjectProvider, SourcePosition,
    SourceProvider, SourceVisitor, TaggedSourceError, WireText, acquire_tagged_source,
    source_object_root, try_project,
};
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[derive(Debug, Default)]
struct DeferredProvider {
    ordinary: Cell<Option<ControlFlow<()>>>,
    tag: Cell<Option<ControlFlow<()>>>,
    acquisitions: Cell<usize>,
}
impl SourceProvider for DeferredProvider {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }
    fn visit_buffered_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        self.acquisitions.set(self.acquisitions.get() + 1);
        Ok(visitor(SourceNode::Null))
    }
    fn visit_source_position(
        &self,
        _: SourcePosition,
        _: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("ordinary acquisition has its checked entrance");
    }
}
impl SourceObjectProvider for DeferredProvider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut resume = || {
            self.ordinary.set(Some(visitor(
                WireText::Utf8("ordinary"),
                SourcePosition::new(0),
            )));
            self.tag.set(Some(visitor(
                WireText::Utf8("kind"),
                SourcePosition::new(1),
            )));
        };
        let callback = RefCell::new(&mut resume as &mut dyn FnMut());
        let error = try_project(&ResumeCallback(&callback), &mut |_| {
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
    }
}

#[test]
fn ordinary_acquisition_stop_prevents_the_later_tag_decoder() {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    #[expect(
        clippy::mut_mut,
        reason = "the signature of the callback it stands for"
    )]
    fn decode(
        state: &mut &mut usize,
        _: &dyn precision_wire_model::SourceValue,
    ) -> Result<ControlFlow<(), ()>, Infallible> {
        **state += 1;
        Ok(ControlFlow::Continue(()))
    }
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature of the callback it stands for"
    )]
    #[expect(
        clippy::mut_mut,
        reason = "the signature of the callback it stands for"
    )]
    fn consume(
        _: &precision_wire_model::TypedFailureCapture,
        state: &mut &mut usize,
        _: &(),
        _: precision_wire_model::BufferedSource<'_>,
    ) -> ControlFlow<()> {
        **state += 1;
        ControlFlow::Continue(())
    }
    for charged in [false, true] {
        let provider = DeferredProvider::default();
        let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
        let context = precision_wire_model::SourceContext::charged(&account);
        let mut decoded = 0;
        let mut effects = 0;
        let flow = source_object_root(&provider, &mut |node| {
            let result = if charged {
                precision_wire_model::with_typed_failure_scope(|capture| {
                    precision_wire_model::acquire_tagged_source_with_state_in(
                        &context,
                        capture,
                        node,
                        "kind",
                        &mut decoded,
                        decode,
                        &mut effects,
                        consume,
                    )
                })
                .map_err(|error| match error {
                    precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    precision_wire_model::TypedFailureBoundaryError::Unreported => {
                        TaggedSourceError::UnreportedTypedFailure
                    }
                })
            } else {
                acquire_tagged_source::<(), Infallible>(
                    node,
                    "kind",
                    &mut |_| {
                        decoded += 1;
                        Ok(ControlFlow::Continue(()))
                    },
                    &mut |(), _| {
                        effects += 1;
                        ControlFlow::Continue(())
                    },
                )
            };
            assert_eq!(provider.ordinary.get(), Some(ControlFlow::Break(())));
            assert_eq!(provider.tag.get(), Some(ControlFlow::Break(())));
            assert_eq!(decoded, 0);
            assert_eq!(effects, 0);
            assert_eq!(provider.acquisitions.get(), 0);
            assert!(
                matches!(
                    result,
                    Err(TaggedSourceError::Projection {
                        source: ProjectionError::ContinueAfterStop
                    })
                ),
                "{result:?}"
            );
            ControlFlow::Continue(())
        });
        assert!(flow.is_continue());
        assert_eq!(
            precision_wire_model::project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
            precision_wire_model::Projection::Completed
        );
    }
}

#[test]
fn stopped_container_check_prevents_tag_and_payload_visits() {
    #[derive(Debug)]
    struct StoppedContainer;
    impl SourceProvider for StoppedContainer {
        fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(ControlFlow::Break(()))
        }
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("stopped container must not replay")
        }
    }
    impl SourceObjectProvider for StoppedContainer {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            panic!("stopped container must not enumerate")
        }
    }

    let mut decoded = 0;
    let mut effects = 0;
    let flow = source_object_root(&StoppedContainer, &mut |node| {
        let projected = acquire_tagged_source::<(), Infallible>(
            node,
            "kind",
            &mut |_| {
                decoded += 1;
                Ok(ControlFlow::Continue(()))
            },
            &mut |(), _| {
                effects += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(projected, precision_wire_model::Projection::Stopped);
        ControlFlow::Continue(())
    });
    assert!(flow.is_continue());
    assert_eq!((decoded, effects), (0, 0));
}

#[test]
fn stopped_tag_decoder_never_delivers_a_payload() {
    #[derive(Debug)]
    struct TagOnly;
    impl SourceProvider for TagOnly {
        fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(ControlFlow::Continue(()))
        }
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(SourceNode::Null)
        }
    }
    impl SourceObjectProvider for TagOnly {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("kind"), SourcePosition::new(0))
        }
    }

    let mut decoded = 0;
    let mut effects = 0;
    let flow = source_object_root(&TagOnly, &mut |node| {
        let projected = acquire_tagged_source::<(), Infallible>(
            node,
            "kind",
            &mut |_| {
                decoded += 1;
                Ok(ControlFlow::Break(()))
            },
            &mut |(), _| {
                effects += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(projected, precision_wire_model::Projection::Stopped);
        ControlFlow::Continue(())
    });
    assert!(flow.is_continue());
    assert_eq!((decoded, effects), (1, 0));
}
