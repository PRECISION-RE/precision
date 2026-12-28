//! Generated internal payload refusal precedes malicious later source faults.
#![cfg(test)]
#![forbid(unsafe_code)]
use precision_wire_model::{
    BufferedSourceError, SourceNode, SourceObjectProvider, SourcePosition, SourceProvider,
    SourceValue, SourceVisitor, WireText,
};
use precision_wire_model_derive::WireSource;
use serde::Deserialize;
use std::ops::ControlFlow;

#[path = "support/measuring_account.rs"]
mod measuring_account;

use measuring_account::within_its_own_peak;

#[derive(Deserialize, WireSource)]
#[serde(tag = "kind")]
#[wire_source(error = ModelError, buffered_error = BufferedModelError)]
enum Model {
    Value { value: u16 },
}

#[derive(Debug)]
struct Zero;
impl SourceValue for Zero {
    fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Clone, Copy)]
enum FaultTiming {
    None,
    BeforePayload,
    AfterPayloadRefusal,
}

#[derive(Debug, bon::Builder)]
struct Provider {
    timing: FaultTiming,
    valid: bool,
}
impl SourceValue for Provider {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        Ok(self.visit_source_root(visitor))
    }
}
impl SourceProvider for Provider {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if position == SourcePosition::new(0) {
            visitor(SourceNode::Text(WireText::Utf8("Value")))
        } else if self.valid {
            visitor(SourceNode::Number("1"))
        } else {
            visitor(SourceNode::Text(WireText::Utf8("bad")))
        }
    }
    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }
}
impl SourceObjectProvider for Provider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(WireText::Utf8("kind"), SourcePosition::new(0))?;
        if matches!(self.timing, FaultTiming::BeforePayload) {
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| ControlFlow::Continue(()))
                    .is_break()
            );
        }
        let flow = visitor(WireText::Utf8("value"), SourcePosition::new(1));
        if flow.is_break() && matches!(self.timing, FaultTiming::AfterPayloadRefusal) {
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| ControlFlow::Continue(()))
                    .is_break()
            );
        }
        flow
    }
}

fn shape_cause(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if matches!(
            error.downcast_ref::<precision_wire_model::SourceShapeError>(),
            Some(precision_wire_model::SourceShapeError::Mismatch {
                expected: precision_wire_model::SourceShape::Number,
                found: precision_wire_model::SourceShape::Text
            })
        ) {
            return true;
        }
        current = error.source();
    }
    false
}

#[test]
fn original_payload_domain_failure_precedes_later_nested_protocol_fault() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let mut effects = 0;
        for timing in [FaultTiming::None, FaultTiming::AfterPayloadRefusal] {
            let provider = Provider::builder().timing(timing).valid(false).build();
            let error = precision_wire_model::project_model_value::<Model, _>(
                &context,
                &provider,
                &mut |_| {
                    effects += 1;
                    ControlFlow::Continue(())
                },
            )
            .unwrap_err();
            assert!(shape_cause(&error), "{timing:?}: {error:?}");
            assert_eq!(effects, 0);
        }
    });
}

#[test]
fn earlier_protocol_failure_stays_first_and_a_fresh_provider_remains_usable() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let Model::Value { value } = serde_json::from_str(r#"{"kind":"Value","value":1}"#).unwrap();
        assert_eq!(value, 1);
        let invalid = Provider::builder()
            .timing(FaultTiming::BeforePayload)
            .valid(false)
            .build();
        let mut effects = 0;
        let error =
            precision_wire_model::project_model_value::<Model, _>(&context, &invalid, &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert!(matches!(
            error,
            precision_wire_model::ModelProjectionError::Protocol {
                source: precision_wire_model::ProjectionError::ZeroRoot
            }
        ));
        assert_eq!(effects, 0);
        let valid = Provider::builder()
            .timing(FaultTiming::None)
            .valid(true)
            .build();
        assert_eq!(
            precision_wire_model::project_model_value::<Model, _>(&context, &valid, &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap_or_else(|error| panic!(
                "valid direct source: {error:?}, refusal {:?}",
                account.refusal()
            )),
            precision_wire_model::Projection::Completed
        );
        assert_eq!(effects, 1);
    });
}

#[test]
fn identifier_failure_and_protocol_fault_keep_their_encounter_order() {
    for timing in [FaultTiming::BeforePayload, FaultTiming::AfterPayloadRefusal] {
        within_its_own_peak(|account| {
            let context = precision_wire_model::SourceContext::charged(account);
            let attempted = std::cell::Cell::new(false);
            let visited = std::cell::Cell::new(0);
            let provider = IdentifierProvider::builder()
                .timing(timing)
                .attempted(&attempted)
                .visited(&visited)
                .build();
            let error = precision_wire_model::project_model_value::<Model, _>(
                &context,
                &provider,
                &mut |_| panic!("failed identifier must not reach its consumer"),
            )
            .unwrap_err();
            assert!(attempted.get(), "{timing:?}: {error:?}");
            if matches!(timing, FaultTiming::BeforePayload) {
                assert_eq!(visited.get(), 0);
                assert!(
                    matches!(
                        error,
                        precision_wire_model::ModelProjectionError::Protocol {
                            source: precision_wire_model::ProjectionError::ZeroRoot
                        }
                    ),
                    "{error:?}"
                );
            } else {
                assert_eq!(visited.get(), 1);
                let mut current: Option<&(dyn std::error::Error + 'static)> = Some(&error);
                let mut unknown = false;
                while let Some(source) = current {
                    unknown |= matches!(
                        source.downcast_ref::<ModelErrorIdentifier>(),
                        Some(ModelErrorIdentifier::Unknown { .. })
                    );
                    current = source.source();
                }
                assert!(unknown, "{error:?}");
            }
        });
    }
}

#[derive(Debug, bon::Builder)]
struct IdentifierProvider<'a> {
    timing: FaultTiming,
    attempted: &'a std::cell::Cell<bool>,
    visited: &'a std::cell::Cell<usize>,
}
impl SourceValue for IdentifierProvider<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::source_object_root(self, visitor)
    }
    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        Ok(self.visit_source_root(visitor))
    }
}
impl SourceProvider for IdentifierProvider<'_> {
    // An internally tagged model replays its members, so its source declares that it can hold them.
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.visited.set(self.visited.get() + 1);
        visitor(SourceNode::Text(WireText::Utf8("unknown")))
    }
}
impl SourceObjectProvider for IdentifierProvider<'_> {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if matches!(self.timing, FaultTiming::BeforePayload) {
            self.attempted.set(true);
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| ControlFlow::Continue(()))
                    .is_break()
            );
        }
        let outcome = visitor(WireText::Utf8("kind"), SourcePosition::new(0));
        if outcome.is_break() && matches!(self.timing, FaultTiming::AfterPayloadRefusal) {
            self.attempted.set(true);
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| ControlFlow::Continue(()))
                    .is_break()
            );
        }
        outcome
    }
}

#[test]
fn buffered_internal_identifier_accepts_a_checked_numeric_view() {
    #[derive(Debug)]
    struct Ordinal;
    impl precision_wire_model::SourceNumber for Ordinal {
        fn offset(&self) -> usize {
            7
        }
        fn visit_bytes(&self, visitor: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()> {
            visitor(b'0')
        }
    }
    #[derive(Debug)]
    struct CheckedProvider;
    impl SourceValue for CheckedProvider {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            precision_wire_model::source_object_root(self, visitor)
        }
        fn visit_staged_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
            Ok(self.visit_source_root(visitor))
        }
        fn visit_buffered_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(self.visit_source_root(visitor))
        }
    }
    impl SourceProvider for CheckedProvider {
        fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(ControlFlow::Continue(()))
        }
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            if position == SourcePosition::new(0) {
                visitor(SourceNode::NumberView(&Ordinal))
            } else {
                visitor(SourceNode::Number("1"))
            }
        }
        fn visit_buffered_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(self.visit_source_position(position, visitor))
        }
    }
    impl SourceObjectProvider for CheckedProvider {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("kind"), SourcePosition::new(0))?;
            visitor(WireText::Utf8("value"), SourcePosition::new(1))
        }
    }
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let mut effects = 0;
        assert_eq!(
            precision_wire_model::project_model_value::<precision_wire_model::Buffered<Model>, _>(
                &context,
                &CheckedProvider,
                &mut |_| {
                    effects += 1;
                    ControlFlow::Continue(())
                },
            )
            .unwrap_or_else(|error| panic!(
                "buffered identifier: {error:?}, refusal {:?}",
                account.refusal()
            )),
            precision_wire_model::Projection::Completed
        );
        assert_eq!(effects, 1);
    });
}

#[derive(Debug, thiserror::Error)]
#[error("fixture callback refused")]
struct CallbackError;

#[test]
fn standalone_collection_preserves_protocol_before_callback_error() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let provider = Provider::builder()
            .timing(FaultTiming::None)
            .valid(true)
            .build();
        let mut callbacks = 0;
        let mut observed = false;
        let outcome = precision_wire_model::source_object_root(&provider, &mut |node| {
            let SourceNode::Object(object) = node else {
                panic!("object fixture")
            };
            let error =
                precision_wire_model::visit_source_member_occurrences(object, &mut |_, _, _| {
                    callbacks += 1;
                    assert!(
                        precision_wire_model::visit_source_child(&Zero, &mut |_| {
                            ControlFlow::Continue(())
                        })
                        .is_break()
                    );
                    Err(CallbackError)
                })
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    precision_wire_model::CollectionSourceError::Projection {
                        index: 0,
                        source: precision_wire_model::ProjectionError::ZeroRoot
                    }
                ),
                "{error:?}"
            );
            observed = true;
            ControlFlow::Break(())
        });
        assert!(outcome.is_break());
        assert!(observed);
        assert_eq!(callbacks, 1);
        let mut effects = 0;
        assert_eq!(
            precision_wire_model::project_model_value::<Model, _>(&context, &provider, &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap_or_else(|error| panic!(
                "fresh source after collection: {error:?}, refusal {:?}",
                account.refusal()
            )),
            precision_wire_model::Projection::Completed
        );
        assert_eq!(effects, 1);
    });
}

#[derive(Debug, Clone, Copy)]
enum AfterRoot {
    Protocol,
    Reenter,
    Unwind,
    CatchUnwind,
}

#[derive(Debug, bon::Builder)]
struct OuterProvider {
    inner: Provider,
    after: AfterRoot,
}
impl SourceValue for OuterProvider {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.inner.visit_source_root(visitor)
    }
    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        let flow = self.inner.visit_staged_source_root(visitor)?;
        assert!(flow.is_break());
        match self.after {
            AfterRoot::Unwind => panic!("fixture outer unwind"),
            AfterRoot::CatchUnwind => {
                assert!(
                    std::panic::catch_unwind(|| panic!("fixture caught nested unwind")).is_err()
                );
            }
            AfterRoot::Reenter => {
                let healthy = Provider::builder()
                    .timing(FaultTiming::None)
                    .valid(true)
                    .build();
                let mut effects = 0;
                assert_eq!(
                    precision_wire_model::project_model_value::<Model, _>(
                        &::precision_wire_model::SourceContext::refusing(),
                        &healthy,
                        &mut |_| {
                            effects += 1;
                            ControlFlow::Continue(())
                        }
                    )
                    .unwrap(),
                    precision_wire_model::Projection::Stopped
                );
                assert_eq!(effects, 0);
            }
            AfterRoot::Protocol => {}
        }
        assert!(
            precision_wire_model::visit_source_child(&Zero, &mut |_| ControlFlow::Continue(()))
                .is_break()
        );
        Ok(flow)
    }
}

#[test]
fn typed_refusal_spans_external_root_and_enclosing_parent_boundaries() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        for after in [
            AfterRoot::Protocol,
            AfterRoot::Reenter,
            AfterRoot::CatchUnwind,
        ] {
            let provider = OuterProvider::builder()
                .inner(
                    Provider::builder()
                        .timing(FaultTiming::AfterPayloadRefusal)
                        .valid(false)
                        .build(),
                )
                .after(after)
                .build();
            let mut effects = 0;
            let mut cause = None;
            let parent = precision_fixtures::model_projection::project_model_source::<u8>(
                &context,
                SourceNode::Number("1"),
                &mut |_| {
                    cause = Some(
                        precision_wire_model::project_model_value::<Model, _>(
                            &context,
                            &provider,
                            &mut |_| {
                                effects += 1;
                                ControlFlow::Continue(())
                            },
                        )
                        .unwrap_err(),
                    );
                    ControlFlow::Break(())
                },
            )
            .unwrap_or_else(|error| {
                panic!("parent source: {error:?}, refusal {:?}", account.refusal())
            });
            assert_eq!(parent, precision_wire_model::Projection::Stopped);
            assert!(shape_cause(&cause.unwrap()), "{after:?}");
            assert_eq!(effects, 0);
        }
    });
}

#[test]
fn typed_capture_unwinds_without_poisoning_a_fresh_operation() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let provider = OuterProvider::builder()
            .inner(
                Provider::builder()
                    .timing(FaultTiming::None)
                    .valid(false)
                    .build(),
            )
            .after(AfterRoot::Unwind)
            .build();
        let mut effects = 0;
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = precision_wire_model::project_model_value::<Model, _>(
                    &context,
                    &provider,
                    &mut |_| {
                        effects += 1;
                        ControlFlow::Continue(())
                    },
                );
            }))
            .is_err()
        );
        assert_eq!(effects, 0);
        let healthy = Provider::builder()
            .timing(FaultTiming::None)
            .valid(true)
            .build();
        assert_eq!(
            precision_wire_model::project_model_value::<Model, _>(&context, &healthy, &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap_or_else(|error| panic!(
                "fresh source after unwind: {error:?}, refusal {:?}",
                account.refusal()
            )),
            precision_wire_model::Projection::Completed
        );
        assert_eq!(effects, 1);
    });
}

#[test]
fn completed_failed_candidate_does_not_stop_a_valid_alternative() {
    within_its_own_peak(|account| {
        let context = precision_wire_model::SourceContext::charged(account);
        let invalid = Provider::builder()
            .timing(FaultTiming::AfterPayloadRefusal)
            .valid(false)
            .build();
        let healthy = Provider::builder()
            .timing(FaultTiming::None)
            .valid(true)
            .build();
        let mut effects = 0;
        assert_eq!(
            precision_fixtures::model_projection::project_model_source::<u8>(
                &context,
                SourceNode::Number("1"),
                &mut |_| {
                    let error = precision_wire_model::project_model_value::<Model, _>(
                        &context,
                        &invalid,
                        &mut |_| {
                            effects += 1;
                            ControlFlow::Continue(())
                        },
                    )
                    .unwrap_err();
                    assert!(shape_cause(&error));
                    precision_wire_model::project_model_value::<Model, _>(
                        &context,
                        &healthy,
                        &mut |_| {
                            effects += 1;
                            ControlFlow::Continue(())
                        },
                    )
                    .unwrap()
                    .into()
                }
            )
            .unwrap(),
            precision_wire_model::Projection::Completed
        );
        assert_eq!(effects, 1);
    });
}
