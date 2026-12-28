use std::ops::ControlFlow;

use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, ModelOperation, ModelVisitor, Projection,
    SourceConstruction, SourceModel, SourceNode, SourceShape, SourceShapeError, WireNode, WireText,
    WireValue,
};

use crate::{BoundedText, BoundedTextSourceError, TextKind, validate_byte_length};

/// Validated decoded text borrowed for one source consumer.
#[derive(Debug)]
struct BoundedTextSource<'source>(WireText<'source>);

impl WireValue for BoundedTextSource<'_> {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(self.0))
    }
}

/// Constructs the bounded text: the characters are collected, then validated by the text's own owner.
impl<K: TextKind> SourceConstruction for BoundedText<K> {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, BoundedTextSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, BoundedTextSourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Text(text) = source else {
            return operation
                .fail(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Text,
                        found: source.shape(),
                    }
                    .into(),
                )
                .map(|_| ControlFlow::Break(()));
        };
        let context = operation.context();
        let length = text.utf8_len();
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Err(source) = validate_byte_length::<K>(length) {
            return operation
                .fail(source.into())
                .map(|_| ControlFlow::Break(()));
        }
        let backing_bytes = u64::try_from(length)
            .map_err(|_| precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?;
        let bytes = text_frame_bytes::<Self>()?;
        let frame = context.reserve(1, bytes);
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = match frame {
            Ok(frame) => frame,
            Err(source) => {
                return operation
                    .fail(precision_wire_model::ProjectionError::from(source).into())
                    .map(|_| ControlFlow::Break(()));
            }
        };
        let mut backing = if backing_bytes == 0 {
            None
        } else {
            match context.reserve(1, backing_bytes) {
                Ok(backing) => Some(backing),
                Err(source) => {
                    return operation
                        .fail(precision_wire_model::ProjectionError::from(source).into())
                        .map(|_| ControlFlow::Break(()));
                }
            }
        };
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut owned = String::new();
        // A fresh String uses the exact requested byte capacity with the pinned Global allocator.
        if let Err(source) = owned.try_reserve_exact(length) {
            return operation
                .fail(BoundedTextSourceError::Allocation(source))
                .map(|_| ControlFlow::Break(()));
        }
        let mut stopped = false;
        let delivered =
            precision_wire_model::try_visit_text_in(context, text, &mut |character: char| {
                if context.checkpoint()?.is_break() {
                    stopped = true;
                    return Ok(ControlFlow::Break(()));
                }
                push_character(&mut owned, character, length)
            });
        let ControlFlow::Continue(source) = delivery_refusal(delivered, &owned, length, stopped)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(source) = source {
            return operation.fail(source).map(|_| ControlFlow::Break(()));
        }
        if validate_collected::<K>(operation, &owned, length)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if operation
            .retain_capacity(&mut backing, BoundedTextSourceError::ConstructionCapacity)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            text: owned,
            kind: std::marker::PhantomData,
        }))
    }
}

/// Validates the collected characters, with the original checkpoint before each one.
///
/// A refusal goes to the operation, whose transferred failure reads as a stop.
fn validate_collected<K: TextKind>(
    operation: &ModelOperation<'_, '_, '_, BoundedTextSourceError>,
    owned: &str,
    length: usize,
) -> Result<ControlFlow<()>, BoundedTextSourceError> {
    let context = operation.context();
    let mut checkpoint = None;
    let validated = super::super::validation::validate_characters::<K>(length, |visitor| {
        for character in owned.chars() {
            match context.checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                Err(source) => {
                    checkpoint = Some(source);
                    return ControlFlow::Break(());
                }
            }
            visitor(character)?;
        }
        ControlFlow::Continue(())
    });
    if let Some(source) = checkpoint {
        return operation
            .fail(source.into())
            .map(|_| ControlFlow::Break(()));
    }
    validated.or_else(|source| {
        operation
            .fail(source.into())
            .map(|_| ControlFlow::Break(()))
    })
}

impl<K: TextKind> SourceModel for BoundedText<K> {
    type Error = BoundedTextSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            BoundedTextSourceError::Shape(_) | BoundedTextSourceError::Validation(_) => {
                SourceFailureClass::SemanticRejection
            }
            BoundedTextSourceError::Projection(_)
            | BoundedTextSourceError::ProducerStopped
            | BoundedTextSourceError::ProducerLength { .. }
            | BoundedTextSourceError::Allocation(_)
            | BoundedTextSourceError::ConstructionCapacity(_) => SourceFailureClass::Operational,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            BoundedTextSourceError::Shape(_)
            | BoundedTextSourceError::Validation(_)
            | BoundedTextSourceError::Projection(_)
            | BoundedTextSourceError::ProducerLength { .. }
            | BoundedTextSourceError::Allocation(_)
            | BoundedTextSourceError::ConstructionCapacity(_)
            | BoundedTextSourceError::ProducerStopped => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Text(text) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: source.shape(),
            }
            .into());
        };
        let length = text.utf8_len();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let mut projection_error = None;
        let validation = super::super::validation::validate_characters::<K>(length, |visitor| {
            match precision_wire_model::try_visit_text_in(context, text, &mut |character| {
                Ok::<_, std::convert::Infallible>(visitor(character))
            }) {
                Ok(projection) => projection.into(),
                Err(precision_wire_model::ProjectionVisitError::Projection { source }) => {
                    projection_error = Some(source);
                    ControlFlow::Break(())
                }
                Err(precision_wire_model::ProjectionVisitError::Visitor { source }) => {
                    match source {}
                }
            }
        });
        let validation = validation.map_err(BoundedTextSourceError::Validation)?;
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        if let Some(source) = projection_error {
            return Err(match source {
                precision_wire_model::ProjectionError::ProducerStopped => {
                    BoundedTextSourceError::ProducerStopped
                }
                source => source.into(),
            });
        }
        if validation.is_break() {
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(Projection::Stopped);
            }
            return Err(BoundedTextSourceError::ProducerStopped);
        }
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<BoundedTextSource<'_>>(),
                size_of::<(WireText<'_>, &mut ModelVisitor<'_>)>(),
                size_of::<ControlFlow<()>>(),
                size_of::<Result<Projection, BoundedTextSourceError>>(),
                size_of::<Result<ControlFlow<(), Projection>, BoundedTextSourceError>>(),
            ],
        )?;
        let outcome = context.with_local_scratch(
            bytes,
            || Ok(visitor(&BoundedTextSource(text)).into()),
            BoundedTextSourceError::Projection,
        )?;
        Ok(match outcome {
            ControlFlow::Break(()) => Projection::Stopped,
            ControlFlow::Continue(projection) => projection,
        })
    }
}

impl<K: TextKind> BufferedSourceConstruction for BoundedText<K> {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, BoundedTextSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, BoundedTextSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl<K: TextKind> precision_wire_model::BufferedSourceModel for BoundedText<K> {
    type Error = BoundedTextSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

/// Bytes of the frame that collects one bounded text.
fn text_frame_bytes<Text>() -> Result<u64, precision_wire_model::ProjectionError> {
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<String>(),
            size_of::<WireText<'_>>(),
            size_of::<bool>(),
            size_of::<Result<(), std::collections::TryReserveError>>(),
            size_of::<
                Result<
                    Projection,
                    precision_wire_model::ProjectionVisitError<BoundedTextSourceError>,
                >,
            >(),
            size_of::<Result<ControlFlow<(), Text>, BoundedTextSourceError>>(),
            size_of::<
                Result<
                    precision_wire_model::ScratchGrant<'_>,
                    precision_wire_model::ScratchRefusal,
                >,
            >(),
            size_of::<precision_wire_model::ScratchGrant<'_>>(),
            size_of::<Option<precision_wire_model::ScratchGrant<'_>>>(),
        ],
    )
}

/// Appends a delivered character, refusing a producer that delivers more bytes than it declared.
fn push_character(
    owned: &mut String,
    character: char,
    length: usize,
) -> Result<ControlFlow<()>, BoundedTextSourceError> {
    let observed = owned
        .len()
        .checked_add(character.len_utf8())
        .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?;
    if observed > length {
        return Err(BoundedTextSourceError::ProducerLength {
            expected: length,
            observed,
        });
    }
    owned.push(character);
    Ok(ControlFlow::Continue(()))
}

/// The refusal a finished delivery leaves, `None` when the whole text arrived.
///
/// `Break` says that the pass stopped.
fn delivery_refusal(
    delivered: Result<
        Projection,
        precision_wire_model::ProjectionVisitError<BoundedTextSourceError>,
    >,
    owned: &str,
    length: usize,
    stopped: bool,
) -> Result<ControlFlow<(), Option<BoundedTextSourceError>>, precision_wire_model::ProjectionError>
{
    let refusal = match delivered {
        Ok(Projection::Completed) if owned.len() == length => None,
        Ok(Projection::Completed) => Some(BoundedTextSourceError::ProducerLength {
            expected: length,
            observed: owned.len(),
        }),
        Ok(Projection::Stopped)
            if stopped || precision_wire_model::projection_checkpoint()?.is_break() =>
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(Projection::Stopped)
        | Err(precision_wire_model::ProjectionVisitError::Projection {
            source: precision_wire_model::ProjectionError::ProducerStopped,
        }) => Some(BoundedTextSourceError::ProducerStopped),
        Err(precision_wire_model::ProjectionVisitError::Projection { source }) => {
            Some(source.into())
        }
        Err(precision_wire_model::ProjectionVisitError::Visitor { source }) => Some(source),
    };
    Ok(ControlFlow::Continue(refusal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext};
    use std::cell::Cell;

    struct Line;
    impl TextKind for Line {
        const LABEL: &'static str = "line";
        const MAX_BYTES: usize = 8;
        const SHAPE: crate::TextShape = crate::TextShape::SingleLine;
    }

    #[test]
    fn bounded_text_inspection_preserves_semantic_and_operational_causes() {
        use precision_wire_model::{ProjectionError, SourceFailureClass};

        let shape = BoundedTextSourceError::Shape(SourceShapeError::Mismatch {
            expected: SourceShape::Text,
            found: SourceShape::Null,
        });
        let protocol = BoundedTextSourceError::Projection(ProjectionError::ZeroRoot);
        assert_eq!(
            BoundedText::<Line>::classify_source_failure(&shape),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            BoundedText::<Line>::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn diagnostic_traversal_preserves_the_text_shape_failure() {
        let mut source = BoundedTextSourceError::Shape(SourceShapeError::Mismatch {
            expected: SourceShape::Text,
            found: SourceShape::Null,
        });
        let mut visitor = |_| panic!("shape failure owns no diagnostic custody");
        assert!(
            BoundedText::<Line>::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(matches!(
            source,
            BoundedTextSourceError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: SourceShape::Null
            })
        ));
    }

    #[derive(Debug, Default)]
    struct Account(Cell<u64>);
    impl ScratchAccount for Account {
        fn reserve(
            &self,
            count: u64,
            size: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
            let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
            self.0
                .set(self.0.get().checked_add(bytes).ok_or(ScratchRefusal)?);
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }
        fn release(&self, _: ReleaseToken, count: u64, size: u64) {
            self.0.set(self.0.get() - count * size);
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn borrowed_text_admits_validation_and_view_with_a_live_sibling() {
        let text = SourceNode::Text(WireText::Utf8("valid"));
        let mut visits = 0;
        let refusal = BoundedText::<Line>::with_source(
            &ModelOperation::raw(&SourceContext::refusing()),
            text,
            &mut |_| {
                visits += 1;
                ControlFlow::Continue(())
            },
        );
        assert!(matches!(
            refusal,
            Err(BoundedTextSourceError::Projection(
                precision_wire_model::ProjectionError::Scratch(_)
            ))
        ));
        assert_eq!(visits, 0);

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome =
            BoundedText::<Line>::with_source(&ModelOperation::raw(&context), text, &mut |_| {
                assert!(account.0.get() > 1);
                visits += 1;
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(outcome, Projection::Completed);
        assert_eq!(visits, 1);
        assert_eq!(account.0.get(), 1);
        drop(sibling);
        assert_eq!(account.0.get(), 0);
    }

    #[test]
    fn borrowed_text_preserves_its_domain_validation_failure() {
        let account = Account::default();
        let context = SourceContext::charged(&account);
        let source = SourceNode::Text(WireText::Utf8("invalid\n"));
        let failure =
            BoundedText::<Line>::with_source(&ModelOperation::raw(&context), source, &mut |_| {
                panic!("invalid text must not be delivered")
            })
            .unwrap_err();
        assert!(matches!(
            failure,
            BoundedTextSourceError::Validation(crate::TextValueError::ControlCharacter { .. })
        ));
        assert_eq!(account.0.get(), 0);
    }

    #[test]
    fn borrowed_text_keeps_an_unexplained_producer_stop_distinct() {
        #[derive(Debug)]
        struct InterruptedText;
        impl precision_wire_model::WireCharacters for InterruptedText {
            fn utf8_len(&self) -> usize {
                1
            }
            fn visit_characters(
                &self,
                _: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                ControlFlow::Break(())
            }
        }

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let source = SourceNode::Text(WireText::Characters(&InterruptedText));
        let failure =
            BoundedText::<Line>::with_source(&ModelOperation::raw(&context), source, &mut |_| {
                panic!("interrupted text must not be delivered")
            })
            .unwrap_err();
        assert!(matches!(failure, BoundedTextSourceError::ProducerStopped));
        assert_eq!(account.0.get(), 0);
    }

    #[test]
    fn borrowed_text_preserves_a_stop_before_later_domain_failure() {
        #[derive(Debug)]
        struct StoppingText<'scope>(&'scope precision_wire_model::TypedFailureCapture);
        impl precision_wire_model::WireCharacters for StoppingText<'_> {
            fn utf8_len(&self) -> usize {
                2
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('a')?;
                assert_eq!(self.0.capture(), Ok(true));
                visitor('\n')
            }
        }

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let mut visits = 0;
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let text = StoppingText(capture);
            let source = SourceNode::Text(WireText::Characters(&text));
            let projected = BoundedText::<Line>::with_source(
                &ModelOperation::raw(&context),
                source,
                &mut |_| {
                    visits += 1;
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
            assert_eq!(projected, Projection::Stopped);
            assert_eq!(visits, 0);
            assert_eq!(account.0.get(), 1);
            Err::<(), _>(std::io::Error::other("original text stop"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original text stop")
        );
        drop(sibling);
        assert_eq!(account.0.get(), 0);
    }

    #[test]
    fn borrowed_text_preserves_a_stop_captured_by_its_consumer() {
        let account = Account::default();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let source = SourceNode::Text(WireText::Utf8("valid"));
            let projected = BoundedText::<Line>::with_source(
                &ModelOperation::raw(&context),
                source,
                &mut |_| {
                    assert!(account.0.get() > 1);
                    assert_eq!(capture.capture(), Ok(true));
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
            assert_eq!(projected, Projection::Stopped);
            assert_eq!(account.0.get(), 1);
            Err::<(), _>(std::io::Error::other("original consumer stop"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original consumer stop")
        );
        drop(sibling);
        assert_eq!(account.0.get(), 0);
    }

    #[test]
    fn borrowed_text_preserves_domain_failure_before_a_later_stop() {
        #[derive(Debug)]
        struct LateStop<'scope>(&'scope precision_wire_model::TypedFailureCapture);
        impl precision_wire_model::WireCharacters for LateStop<'_> {
            fn utf8_len(&self) -> usize {
                1
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                assert!(visitor('\n').is_break());
                assert_eq!(self.0.capture(), Ok(true));
                ControlFlow::Continue(())
            }
        }

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let text = LateStop(capture);
            let source = SourceNode::Text(WireText::Characters(&text));
            let failure = BoundedText::<Line>::with_source(
                &ModelOperation::raw(&context),
                source,
                &mut |_| panic!("invalid text must not be delivered"),
            )
            .unwrap_err();
            assert!(matches!(&failure, BoundedTextSourceError::Validation(_)));
            Err::<(), _>(failure)
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                BoundedTextSourceError::Validation(_)
            ))
        ));
        assert_eq!(account.0.get(), 0);
    }
}
