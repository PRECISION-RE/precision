//! Declaration-owned source fields use Deserialize names and typed conversion stages.
#![cfg(test)]
#![forbid(unsafe_code)]
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, ScalarSourceError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = DeclarationView)]
#[wire_source(error = DeclarationSourceError)]
struct Declaration {
    flag: bool,
    #[serde(rename(serialize = "output-values", deserialize = "input-values"))]
    values: Vec<Option<u16>>,
    title: String,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ExternalInspectionView)]
#[wire_source(error = ExternalInspectionError)]
enum ExternalInspection {
    Value { amount: u16 },
}

#[test]
fn external_inspection_follows_the_selected_payload_model() {
    use precision_wire_model::{SourceFailureClass, SourceModel};

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"Value":{"amount":"wrong"}}"#, &memory).unwrap();
    let error = document
        .with_model::<ExternalInspection, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap_err();
    match error {
        ModelSourceError::Domain { source } => {
            assert_eq!(
                ExternalInspection::classify_source_failure(&source),
                SourceFailureClass::SemanticRejection
            );
        }
        other => panic!("expected external payload rejection, got {other:?}"),
    }
}

#[test]
fn generated_field_inspection_preserves_nested_occurrence_and_cause() {
    use precision_wire_model::{SequenceModelError, SourceFailureClass, SourceModel};

    let error = ObjectModelError::Declaration {
        source: DeclarationSourceError::Field1 {
            source: Box::new(ModelProjectionError::Domain {
                source: SequenceModelError::Elements(CollectionSourceError::Projection {
                    index: 3,
                    source: precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
                }),
            }),
        },
    };
    assert_eq!(
        Declaration::classify_source_failure(&error),
        SourceFailureClass::Operational
    );
    assert!(matches!(error, ObjectModelError::Declaration {
        source: DeclarationSourceError::Field1 { source },
    } if matches!(*source, ModelProjectionError::Domain {
        source: SequenceModelError::Elements(CollectionSourceError::Projection { index: 3, .. }),
    })));
}

thread_local! {
    static COUNTED_MODEL_PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DEFAULT_ADMISSION_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TUPLE_FIELD_PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static OWNED_FIELD_PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Debug, Serialize)]
struct OwnedCounted(u64);

impl precision_wire_model::WireValue for OwnedCounted {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        OWNED_FIELD_PROJECTIONS.with(|count| count.set(count.get() + 1));
        visitor(precision_wire_model::WireNode::Unsigned(self.0))
    }
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = OwnedCanonicalView)]
struct OwnedCanonical {
    z: OwnedCounted,
    a: OwnedCounted,
}

#[test]
fn owned_canonical_consumers_select_each_value_once_in_both_modes() {
    use precision_project_format::{ByteSink, CompareSink, CountSink, HashSink, emit_scoped};

    let value = OwnedCanonical {
        z: OwnedCounted(2),
        a: OwnedCounted(1),
    };
    let expected = br#"{"a":1,"z":2}"#;
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        OWNED_FIELD_PROJECTIONS.with(|count| count.set(0));
        let mut bytes = ByteSink::default();
        emit_scoped(&value, mode, &mut bytes).unwrap();
        assert_eq!(bytes.into_bytes(), expected);
        OWNED_FIELD_PROJECTIONS.with(|count| assert_eq!(count.get(), 2));

        let mut count = CountSink::default();
        emit_scoped(&value, mode, &mut count).unwrap();
        assert_eq!(count.count(), expected.len() as u64);
        let mut compare = CompareSink::new(expected);
        emit_scoped(&value, mode, &mut compare).unwrap();
        compare.finish().unwrap();
        let mut hash = HashSink::new();
        emit_scoped(&value, mode, &mut hash).unwrap();
        let mut oracle = precision_binary_model::InputIdentityHasher::new();
        oracle.update(expected);
        assert_eq!(hash.finish(), oracle.finish());
        OWNED_FIELD_PROJECTIONS.with(|count| assert_eq!(count.get(), 8));
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoppingDefault(bool);

impl precision_wire_model::WireValue for StoppingDefault {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl precision_wire_model::SourceModel for StoppingDefault {
    type Error = <bool as precision_wire_model::SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <bool as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <bool as precision_wire_model::SourceModel>::with_source(operation, source, visitor)
    }
}

impl precision_wire_model::SourceDefault for StoppingDefault {
    fn default_value() -> &'static dyn precision_wire_model::WireValue {
        DEFAULT_ADMISSION_PENDING.with(|pending| pending.set(true));
        &false
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = DefaultDeclarationView)]
#[wire_source(error = DefaultDeclarationSourceError)]
struct DefaultDeclaration {
    #[serde(default)]
    value: StoppingDefault,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoppingTupleField(bool);

impl precision_wire_model::WireValue for StoppingTupleField {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl precision_wire_model::SourceModel for StoppingTupleField {
    type Error = <bool as precision_wire_model::SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <bool as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: precision_wire_model::SourceNode<'_>,
        _: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        DEFAULT_ADMISSION_PENDING.with(|pending| pending.set(true));
        let reservation = operation.context().reserve(1, 1);
        if precision_wire_model::projection_checkpoint()
            .unwrap()
            .is_break()
        {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        drop(reservation);
        panic!("tuple field stop was not raised")
    }
}

impl precision_wire_model::BufferedSourceModel for StoppingTupleField {
    type Error = <Self as precision_wire_model::SourceModel>::Error;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <Self as precision_wire_model::SourceModel>::with_source(operation, source.node(), visitor)
    }
}

#[derive(Debug, Deserialize, WireSource)]
#[serde(tag = "kind", content = "data")]
#[wire_source(error = StoppingTupleSourceError)]
enum StoppingTuple {
    Pair(StoppingTupleField, bool),
}

#[derive(Debug, Deserialize)]
struct LateFailTupleField(bool);
impl precision_wire_model::WireValue for LateFailTupleField {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}
impl precision_wire_model::SourceModel for LateFailTupleField {
    type Error = std::io::Error;
    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }
    fn with_source(
        _: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let invocation = TUPLE_FIELD_PROJECTIONS.with(|count| {
            let next = count.get() + 1;
            count.set(next);
            next
        });
        if invocation > 1 {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
        }
        Ok(visitor(&true).into())
    }
}
impl precision_wire_model::BufferedSourceModel for LateFailTupleField {
    type Error = <Self as precision_wire_model::SourceModel>::Error;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <Self as precision_wire_model::SourceModel>::with_source(operation, source.node(), visitor)
    }
}
#[derive(Debug, Deserialize, WireSource)]
#[serde(tag = "kind", content = "data")]
#[wire_source(error = LateFailTupleSourceError)]
enum LateFailTuple {
    Pair(LateFailTupleField, bool),
}

#[derive(Debug)]
struct TupleSource {
    visited: std::cell::Cell<usize>,
}
impl precision_wire_model::SourceProvider for TupleSource {
    fn visit_source_position(
        &self,
        position: precision_wire_model::SourcePosition,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.visited.set(self.visited.get() + 1);
        visitor(precision_wire_model::SourceNode::Boolean(
            position.value() == 0,
        ))
    }
}
impl precision_wire_model::SourceSequenceProvider for TupleSource {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(precision_wire_model::SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(precision_wire_model::SourcePosition::new(0))?;
        visitor(precision_wire_model::SourcePosition::new(1))
    }
}

#[derive(Debug)]
struct StoppingAccount<'a> {
    capture: &'a precision_wire_model::TypedFailureCapture,
    refuse: bool,
}
impl precision_wire_model::ScratchAccount for StoppingAccount<'_> {
    fn reserve(
        &self,
        _: u64,
        _: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
    {
        if DEFAULT_ADMISSION_PENDING.with(|pending| pending.replace(false)) {
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refuse {
                return Err(precision_wire_model::ScratchRefusal);
            }
        }
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }
    fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}
    fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
        Ok(())
    }
}

#[test]
fn missing_default_admission_preserves_an_outer_stop_before_the_model_visitor() {
    use precision_wire_model::SourceModel;

    #[derive(Debug)]
    struct EmptyObject;
    impl precision_wire_model::SourceProvider for EmptyObject {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            _: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("empty object has no positions")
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
    for refuse in [false, true] {
        DEFAULT_ADMISSION_PENDING.with(|pending| pending.set(false));
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StoppingAccount { capture, refuse };
            let context = precision_wire_model::SourceContext::charged(&account);
            let _ = precision_wire_model::source_object_root(&EmptyObject, &mut |source| {
                let projected = DefaultDeclaration::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("stopped model visitor"),
                );
                assert!(matches!(
                    projected,
                    Ok(precision_wire_model::Projection::Stopped)
                ));
                ControlFlow::Continue(())
            });
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step under one account"
)]
#[test]
fn validation_release_stop_precedes_the_model_visitor() {
    #[derive(Debug)]
    struct ReleaseStoppingAccount<'a> {
        capture: &'a precision_wire_model::TypedFailureCapture,
        armed: &'a std::cell::Cell<bool>,
        stopped: &'a std::cell::Cell<bool>,
    }
    #[derive(Debug)]
    struct EmptyObject<'a>(&'a std::cell::Cell<bool>);
    use precision_wire_model::SourceModel;
    impl precision_wire_model::SourceProvider for EmptyObject<'_> {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            _: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("empty object has no positions")
        }
    }
    impl precision_wire_model::SourceObjectProvider for EmptyObject<'_> {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(
                precision_wire_model::WireText<'_>,
                precision_wire_model::SourcePosition,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.0.set(true);
            ControlFlow::Continue(())
        }
    }
    impl precision_wire_model::ScratchAccount for ReleaseStoppingAccount<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
        {
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }
        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {
            if self.armed.replace(false) {
                assert_eq!(self.capture.capture(), Ok(true));
                self.stopped.set(true);
            }
        }
        fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
            Ok(())
        }
    }
    #[derive(Debug, Default)]
    struct PreparationAccount {
        depth: std::cell::Cell<usize>,
        retired: std::cell::Cell<u64>,
        stopped: std::cell::Cell<bool>,
    }

    struct PreparationFrame<'account> {
        account: &'account PreparationAccount,
        outer: bool,
    }

    impl precision_wire_model::LocalScratchFrame for PreparationFrame<'_> {
        fn retire_preparation(&mut self, bytes: u64) {
            if self.outer {
                self.account.retired.set(self.account.retired.get() + bytes);
            }
        }
    }

    const FINISHED_PREPARATION: u64 = (size_of::<precision_wire_model::SourceNode<'_>>()
        + size_of::<precision_wire_model::LocalScratchPreparation<'_>>())
        as u64;

    impl precision_wire_model::ScratchAccount for PreparationAccount {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
        {
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }

        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}

        fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
            Ok(())
        }

        fn checkpoint(&self) -> ControlFlow<()> {
            if self.retired.get() >= FINISHED_PREPARATION {
                self.stopped.set(true);
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }

        fn can_retire_local_preparation(&self) -> bool {
            true
        }

        fn with_prepared_local_scratch(
            &self,
            _: u64,
            resume: &mut dyn FnMut(Option<&mut dyn precision_wire_model::LocalScratchFrame>),
        ) -> Result<(), precision_wire_model::ScratchRefusal> {
            let depth = self.depth.replace(self.depth.get() + 1);
            resume(Some(&mut PreparationFrame {
                account: self,
                outer: depth == 0,
            }));
            self.depth.set(depth);
            Ok(())
        }
    }

    DEFAULT_ADMISSION_PENDING.with(|pending| pending.set(false));
    let armed = std::cell::Cell::new(false);
    let stopped = std::cell::Cell::new(false);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = ReleaseStoppingAccount {
            capture,
            armed: &armed,
            stopped: &stopped,
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let _ = precision_wire_model::source_object_root(&EmptyObject(&armed), &mut |source| {
            let projected = DefaultDeclaration::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                source,
                &mut |_| panic!("visitor after release stop"),
            );
            assert!(matches!(
                projected,
                Ok(precision_wire_model::Projection::Stopped)
            ));
            ControlFlow::Break(())
        });
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(stopped.get());
    DEFAULT_ADMISSION_PENDING.with(|pending| assert!(!pending.get()));
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
    );

    let account = PreparationAccount::default();
    let context = precision_wire_model::SourceContext::charged(&account);
    let _ = precision_wire_model::source_object_root(&EmptyObject(&armed), &mut |source| {
        let projection = DefaultDeclaration::with_source_before_delivery(
            &precision_wire_model::ModelOperation::raw(&context),
            source,
            Some(&mut || panic!("semantic validation after preparation stop")),
            &mut |_| panic!("visitor after preparation stop"),
        );
        assert!(matches!(
            projection,
            Ok(precision_wire_model::Projection::Stopped)
        ));
        ControlFlow::Break(())
    });
    assert_eq!(account.retired.get(), FINISHED_PREPARATION);
    assert!(account.stopped.get());
}

#[test]
fn selected_field_error_precedes_a_later_release_stop() {
    use precision_wire_model::SourceModel;

    type Failure = ModelProjectionError<<StoppingDefault as SourceModel>::Error>;

    #[derive(Debug)]
    struct InvalidObject<'a>(&'a std::cell::Cell<bool>);
    impl precision_wire_model::SourceProvider for InvalidObject<'_> {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            visitor: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            let outcome = visitor(precision_wire_model::SourceNode::Text(
                precision_wire_model::WireText::Utf8("invalid"),
            ));
            self.0.set(true);
            outcome
        }
    }
    impl precision_wire_model::SourceObjectProvider for InvalidObject<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(
                precision_wire_model::WireText<'_>,
                precision_wire_model::SourcePosition,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(
                precision_wire_model::WireText::Utf8("value"),
                precision_wire_model::SourcePosition::new(0),
            )
        }
    }
    #[derive(Debug)]
    struct LaterStop<'a> {
        capture: &'a precision_wire_model::TypedFailureCapture,
        armed: &'a std::cell::Cell<bool>,
        stopped: &'a std::cell::Cell<bool>,
    }
    impl precision_wire_model::ScratchAccount for LaterStop<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
        {
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }
        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {
            if self.armed.replace(false) {
                assert_eq!(self.capture.capture(), Ok(false));
                self.stopped.set(true);
            }
        }
        fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
            Ok(())
        }
    }
    let armed = std::cell::Cell::new(false);
    let stopped = std::cell::Cell::new(false);
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = LaterStop {
            capture,
            armed: &armed,
            stopped: &stopped,
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let _ = precision_wire_model::source_object_root(&InvalidObject(&armed), &mut |source| {
            let measured = allocation_counter::measure(|| {
                let projected = DefaultDeclaration::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("invalid field reached visitor"),
                );
                assert!(matches!(
                    projected,
                    Err(precision_wire_model::ObjectModelError::Members(
                        precision_wire_model::CollectionSourceError::Element {
                            source: DefaultDeclarationSourceError::Field0 { .. },
                            ..
                        }
                    ))
                ));
            });
            assert!(measured.count_total <= 1, "{measured:?}");
            assert!(
                measured.bytes_total <= size_of::<Failure>() as u64,
                "{measured:?}"
            );
            assert_eq!(measured.bytes_current, 0, "{measured:?}");
            ControlFlow::Break(())
        });
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(stopped.get());
    assert!(
        matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn tuple_validation_stops_before_the_next_element_and_model_visitor() {
    use precision_wire_model::SourceModel;

    let StoppingTuple::Pair(StoppingTupleField(first), second) =
        serde_json::from_slice(br#"{"kind":"Pair","data":[true,false]}"#).unwrap();
    assert!(first && !second);
    for refuse in [false, true] {
        DEFAULT_ADMISSION_PENDING.with(|pending| pending.set(false));
        let sequence = TupleSource {
            visited: std::cell::Cell::new(0),
        };
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StoppingAccount { capture, refuse };
            let context = precision_wire_model::SourceContext::charged(&account);
            let _ = precision_wire_model::source_sequence_root(&sequence, &mut |source| {
                let projected = __StoppingTupleSourceErrorPayload0::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("stopped tuple visitor"),
                );
                assert!(matches!(
                    projected,
                    Ok(precision_wire_model::Projection::Stopped)
                ));
                ControlFlow::Continue(())
            });
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(sequence.visited.get(), 1);
    }
}

#[test]
fn tuple_replay_returns_the_original_late_element_failure() {
    use precision_wire_model::SourceModel;

    type Failure = ModelProjectionError<<LateFailTupleField as SourceModel>::Error>;

    let LateFailTuple::Pair(LateFailTupleField(first), second) =
        serde_json::from_slice(br#"{"kind":"Pair","data":[true,false]}"#).unwrap();
    assert!(first && !second);
    TUPLE_FIELD_PROJECTIONS.with(|count| count.set(0));
    let sequence = TupleSource {
        visited: std::cell::Cell::new(0),
    };
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = StoppingAccount {
            capture,
            refuse: false,
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let mut result = None;
        let measured = allocation_counter::measure(|| {
            let _ = precision_wire_model::source_sequence_root(&sequence, &mut |source| {
                result = Some(__LateFailTupleSourceErrorPayload0::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |view| match precision_wire_model::project(view, &mut |node| {
                        let precision_wire_model::WireNode::Sequence(elements) = node else {
                            panic!("tuple sequence")
                        };
                        elements.visit_elements(&mut |_| ControlFlow::Continue(()))
                    }) {
                        Ok(precision_wire_model::Projection::Stopped) => ControlFlow::Break(()),
                        other => panic!("expected retained tuple failure: {other:?}"),
                    },
                ));
                ControlFlow::Continue(())
            });
        });
        assert!(measured.count_total <= 1, "{measured:?}");
        assert!(
            measured.bytes_total <= size_of::<Failure>() as u64,
            "{measured:?}"
        );
        assert_eq!(
            u64::try_from(measured.count_current).unwrap(),
            measured.count_total
        );
        let error = result
            .expect("tuple result")
            .expect_err("late element failure");
        let mut source: Option<&(dyn std::error::Error + 'static)> = Some(&error);
        let mut interrupted = false;
        while let Some(cause) = source {
            if cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::Interrupted)
            {
                interrupted = true;
            }
            source = cause.source();
        }
        assert!(interrupted);
        Ok::<_, std::io::Error>(())
    });
    assert!(outcome.is_ok());
    TUPLE_FIELD_PROJECTIONS.with(|count| assert_eq!(count.get(), 2));
}

#[derive(Debug, Serialize, Deserialize)]
struct Counted(bool);

impl precision_wire_model::WireValue for Counted {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl precision_wire_model::SourceModel for Counted {
    type Error = <bool as precision_wire_model::SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <bool as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        COUNTED_MODEL_PROJECTIONS.with(|count| count.set(count.get() + 1));
        <bool as precision_wire_model::SourceModel>::with_source(operation, source, visitor)
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = CountedDeclarationView)]
#[wire_source(error = CountedDeclarationSourceError)]
struct CountedDeclaration {
    z: Counted,
    a: Counted,
}

#[test]
fn canonical_replay_does_not_reconstruct_unselected_declared_fields() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        COUNTED_MODEL_PROJECTIONS.with(|count| count.set(0));
        let outcome = precision_project_format::validate_stored_root_checked::<
            CountedDeclaration,
            _,
            _,
        >(br#"{"a":true,"z":false}"#, mode, &memory, &|| {
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
        assert!(outcome.is_continue());
        COUNTED_MODEL_PROJECTIONS.with(|count| assert_eq!(count.get(), 4));
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn asymmetric_names_nested_fields_and_escaped_names_follow_the_actual_declaration() {
    for bytes in [
        br#"{"flag":true,"input-values":[null,65535],"title":"a\u00e9"}"#.as_slice(),
        br#"{"title":"","input-\u0076alues":[],"flag":false}"#.as_slice(),
    ] {
        source_parity::parity::<Declaration>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
}

#[test]
fn field_validation_finishes_before_consumer_and_preserves_the_original_cause() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"flag":true,"input-values":[65536],"title":"later"}"#;
    assert!(serde_json::from_slice::<Declaration>(bytes).is_err());
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<Declaration, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert_eq!(effects, 0);
    let ModelSourceError::Domain {
        source:
            ObjectModelError::Members(CollectionSourceError::Element {
                index: 1,
                source:
                    DeclarationSourceError::Field1 {
                        source: field_child,
                    },
            }),
    } = &error
    else {
        panic!("original nested field refusal: {error:?}")
    };
    let ModelProjectionError::Domain {
        source:
            precision_wire_model::SequenceModelError::Elements(CollectionSourceError::Element {
                index: 0,
                source:
                    ModelProjectionError::Domain {
                        source:
                            ModelProjectionError::Domain {
                                source: ScalarSourceError::Integer { target, source },
                            },
                    },
            }),
    } = field_child.as_ref()
    else {
        panic!("original nested field refusal: {error:?}")
    };
    assert_eq!(*target, "u16");
    assert_eq!(source.kind(), &std::num::IntErrorKind::PosOverflow);
}

#[test]
fn duplicate_missing_and_unknown_fields_remain_distinct_with_bounded_context() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (
            br#"{"flag":true,"flag":false,"input-values":[],"title":""}"#.as_slice(),
            "duplicate",
        ),
        (br#"{"flag":true,"input-values":[]}"#.as_slice(), "missing"),
        (
            br#"{"flag":true,"input-values":[],"title":"","unknown":null}"#.as_slice(),
            "unknown",
        ),
        (
            br#"{"flag":"invalid","unknown":null,"flag":false,"input-values":[],"title":""}"#
                .as_slice(),
            "first-field",
        ),
    ] {
        assert!(serde_json::from_slice::<Declaration>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let error = document
            .with_model::<Declaration, Infallible>(&mut |_| {
                panic!("invalid declaration reached sink")
            })
            .unwrap_err();
        match (expected, error) {
            (
                "duplicate",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index: 1,
                            source: DeclarationSourceError::Duplicate { field: "flag" },
                        }),
                },
            )
            | (
                "missing",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Declaration {
                            source: DeclarationSourceError::Missing { field: "title" },
                        },
                },
            )
            | (
                "unknown",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index: 3,
                            source: DeclarationSourceError::Unknown { decoded_bytes: 7 },
                        }),
                },
            )
            | (
                "first-field",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index: 0,
                            source: DeclarationSourceError::Field0 { .. },
                        }),
                },
            ) => {}
            (_, error) => panic!("wrong declaration stage: {error:?}"),
        }
    }
}

#[test]
fn generated_scope_preserves_stop_unwind_and_reuse() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(
        br#"{"flag":true,"input-values":[null,1],"title":"x"}"#,
        &memory,
    )
    .unwrap();
    assert_eq!(
        document
            .with_model::<Declaration, Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        precision_wire_model::Projection::Stopped
    );
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<Declaration, Infallible>(&mut |_| {
            panic!("generated model callback unwind")
        });
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        document
            .with_model::<Declaration, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        precision_wire_model::Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn gigantic_denied_name_retains_only_its_exact_decoded_measure() {
    let name = "x".repeat(200_000);
    let bytes = format!("{{\"{name}\":null}}");
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(precision_resource_bounds::ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let mut error = None;
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        error = Some(
            document
                .with_model::<Declaration, Infallible>(&mut |_| panic!("denied name reached sink"))
                .unwrap_err(),
        );
    });
    assert!(
        matches!(
            &error,
            Some(ModelSourceError::Domain {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 0,
                    source: DeclarationSourceError::Unknown {
                        decoded_bytes: 200_000
                    }
                })
            })
        ),
        "{error:?}"
    );
    assert!(
        measured.bytes_max <= bounds.limit(precision_resource_bounds::ResourceBound::PassMemory),
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "generated unknown name requested/Layout peak {} bytes",
        measured.bytes_max
    );
}

#[test]
fn denied_name_records_original_admission_operands() {
    use precision_resource_bounds::{ResourceAdmission, ResourceBound, ResourceBoundError};
    use std::cell::Cell;

    struct RecordingAdmission {
        bounds: ResourceBounds,
        failure: Cell<Option<(&'static str, u64, u64)>>,
    }
    impl ResourceAdmission for RecordingAdmission {
        type Error = ResourceBoundError;
        type Registration = ();

        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }

        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            self.bounds.checked_total(bound, current, additional)
        }

        fn admit_live_memory(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            let admitted = self
                .bounds
                .admit_live_memory(current, additional, registration);
            if admitted.is_err() && self.failure.get().is_none() {
                self.failure.set(Some(("ordinary", current, additional)));
            }
            admitted
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            let admitted = self
                .bounds
                .admit_source_scratch(current, additional, registration);
            if admitted.is_err() && self.failure.get().is_none() {
                self.failure.set(Some(("source", current, additional)));
            }
            admitted
        }
    }

    let name = "x".repeat(200_000);
    let bytes = format!("{{\"{name}\":null}}");
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let admission = RecordingAdmission {
        bounds,
        failure: Cell::new(None),
    };
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    let outcome =
        document.with_model::<Declaration, Infallible>(&mut |_| panic!("denied name reached sink"));
    eprintln!(
        "admission operands after completion: {:?}; outcome: {outcome:?}",
        admission.failure.get()
    );
    assert!(matches!(
        outcome,
        Err(ModelSourceError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 0,
                source: DeclarationSourceError::Unknown {
                    decoded_bytes: 200_000
                },
            }),
        })
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

type OptionalCount = Option<u16>;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ImplicitOptionView)]
#[wire_source(error = ImplicitOptionSourceError)]
struct ImplicitOption {
    required: u8,
    optional: OptionalCount,
}

#[test]
fn implicit_missing_option_alias_emits_owned_null_in_both_modes() {
    let bytes = br#"{"required":1}"#;
    let owned: ImplicitOption = serde_json::from_slice(bytes).unwrap();
    assert_eq!(owned.required, 1);
    assert_eq!(owned.optional, None);
    assert_eq!(
        serde_json::to_value(&owned).unwrap(),
        serde_json::json!({"required":1,"optional":null})
    );
    source_parity::parity::<ImplicitOption>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
}

#[test]
fn positional_named_declarations_preserve_owned_acceptance_and_object_emission() {
    let producer = br#"["native","1.2.3"]"#;
    let declaration = br#"[true,[null,65535],"a\u00e9"]"#;
    assert!(serde_json::from_slice::<precision_claims::Producer>(producer).is_ok());
    assert!(serde_json::from_slice::<Declaration>(declaration).is_ok());
    source_parity::parity::<precision_claims::Producer>(
        producer,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity::<Declaration>(
        declaration,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity::<ImplicitOption>(
        b"[1,null]",
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[test]
fn positional_named_fields_preserve_arity_and_late_typed_conversion() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (br"[true,[]]".as_slice(), "missing"),
        (br#"[true,[],"",0]"#.as_slice(), "extra"),
    ] {
        assert!(serde_json::from_slice::<Declaration>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<Declaration, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert_eq!(effects, 0);
        match (expected, error) {
            (
                "missing",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Declaration {
                            source:
                                DeclarationSourceError::MissingElement {
                                    expected_fields: 3,
                                    actual_fields: 2,
                                },
                        },
                },
            )
            | (
                "extra",
                ModelSourceError::Domain {
                    source:
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index: 3,
                            source:
                                DeclarationSourceError::UnexpectedElement {
                                    expected_fields: 3,
                                    index: 3,
                                },
                        }),
                },
            ) => {}
            (_, error) => panic!("wrong positional declaration cause: {error:?}"),
        }
    }
    let document = SourceDocument::parse(br#"[true,[65536],""]"#, &memory).unwrap();
    let error = document
        .with_model::<Declaration, Infallible>(&mut |_| panic!("invalid late element reached sink"))
        .unwrap_err();
    assert!(
        matches!(&error, ModelSourceError::Domain { source: ObjectModelError::Members(CollectionSourceError::Element { index: 1, source: DeclarationSourceError::Field1 { source: field_child } }) } if matches!(field_child.as_ref(), ModelProjectionError::Domain { source: precision_wire_model::SequenceModelError::Elements(CollectionSourceError::Element { index: 0, source: ModelProjectionError::Domain { source: ModelProjectionError::Domain { source: ScalarSourceError::Integer { target: "u16", source } } } }) } if source.kind() == &std::num::IntErrorKind::PosOverflow))
    );
}

#[test]
fn positional_implicit_option_still_requires_its_declared_slot() {
    assert!(serde_json::from_slice::<ImplicitOption>(b"[1]").is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[1]", &memory).unwrap();
    let mut effects = 0;
    let refusal = document.with_model::<ImplicitOption, Infallible>(&mut |_| {
        effects += 1;
        Ok(ControlFlow::Continue(()))
    });
    assert!(matches!(
        refusal,
        Err(ModelSourceError::Domain {
            source: ObjectModelError::Declaration {
                source: ImplicitOptionSourceError::MissingElement {
                    expected_fields: 2,
                    actual_fields: 1
                }
            }
        })
    ));
    assert_eq!(effects, 0);
}
