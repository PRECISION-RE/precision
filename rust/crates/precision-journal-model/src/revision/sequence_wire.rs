use std::ops::ControlFlow;

use precision_decimal_integer::DecimalText;
use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};

use super::Sequence;

impl WireValue for Sequence {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(WireText::Characters(self)))
    }
}

impl WireCharacters for Sequence {
    fn utf8_len(&self) -> usize {
        DecimalText::new(self.get()).utf8_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        DecimalText::new(self.get()).visit_characters(visitor)
    }
}

impl precision_wire_model::SourceConstruction for Sequence {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            precision_decimal_integer::DecimalSourceError,
        >,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, precision_decimal_integer::DecimalSourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let precision_wire_model::SourceNode::Text(text) = source else {
            return operation
                .fail(
                    precision_wire_model::SourceShapeError::Mismatch {
                        expected: precision_wire_model::SourceShape::Text,
                        found: source.shape(),
                    }
                    .into(),
                )
                .map(|_| ControlFlow::Break(()));
        };
        match precision_decimal_integer::parse_decimal_text::<u64>(text) {
            Ok(outcome) => Ok(outcome.map_continue(Sequence::new)),
            Err(source) => operation.fail(source).map(|_| ControlFlow::Break(())),
        }
    }
}

impl precision_wire_model::SourceModel for Sequence {
    type Error = precision_decimal_integer::DecimalSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as precision_wire_model::SourceConstruction>::construct_direct(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl precision_wire_model::BufferedSourceConstruction for Sequence {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            precision_decimal_integer::DecimalSourceError,
        >,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, precision_decimal_integer::DecimalSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for Sequence {
    type Error = precision_decimal_integer::DecimalSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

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
        let ControlFlow::Continue(value) =
            <Self as precision_wire_model::BufferedSourceConstruction>::construct_buffered(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_inspection_keeps_noncanonical_spelling_semantic() {
        use precision_wire_model::{SourceFailureClass, SourceModel};

        let error =
            precision_decimal_integer::DecimalSourceError::NotCanonical { decoded_bytes: 2 };
        assert_eq!(
            Sequence::classify_source_failure(&error),
            SourceFailureClass::SemanticRejection
        );
    }

    #[test]
    fn sequence_source_accepts_only_the_canonical_decimal_spelling() {
        use precision_wire_model::{SourceModel, SourceNode, WireText, project};
        for spelling in ["0", "18446744073709551615"] {
            let mut projected = String::new();
            let outcome = <Sequence as SourceModel>::with_source(
                &::precision_wire_model::ModelOperation::raw(
                    &::precision_wire_model::SourceContext::refusing(),
                ),
                SourceNode::Text(WireText::Utf8(spelling)),
                &mut |view| {
                    let _ = project(view, &mut |node| {
                        if let WireNode::Text(text) = node {
                            let _ = text.visit_characters(&mut |character| {
                                projected.push(character);
                                ControlFlow::Continue(())
                            });
                        }
                        ControlFlow::Continue(())
                    });
                    ControlFlow::Continue(())
                },
            );
            assert!(outcome.is_ok(), "{spelling}");
            assert_eq!(projected, spelling);
        }
        for spelling in ["01", "+1", "-1", "1.0", ""] {
            assert!(
                <Sequence as SourceModel>::with_source(
                    &::precision_wire_model::ModelOperation::raw(
                        &::precision_wire_model::SourceContext::refusing()
                    ),
                    SourceNode::Text(WireText::Utf8(spelling)),
                    &mut |_| ControlFlow::Continue(()),
                )
                .is_err(),
                "{spelling:?}"
            );
        }
    }

    #[test]
    fn canonical_sequence_text_is_exact_repeatable_and_stops_immediately() {
        for value in [0, 1, 9_007_199_254_740_992, u64::MAX] {
            let sequence = Sequence::new(value);
            let expected = value.to_string();
            assert_eq!(sequence.utf8_len(), expected.len());
            assert!(
                precision_wire_model::project(&sequence, &mut |node| {
                    assert!(matches!(node, WireNode::Text(WireText::Characters(_))));
                    ControlFlow::Continue(())
                })
                .is_ok()
            );
            for _ in 0..2 {
                let mut text = String::new();
                assert!(
                    sequence
                        .visit_characters(&mut |character| {
                            text.push(character);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                assert_eq!(text, expected);
            }
            let mut visits = 0;
            assert!(
                sequence
                    .visit_characters(&mut |_| {
                        visits += 1;
                        ControlFlow::Break(())
                    })
                    .is_break()
            );
            assert_eq!(visits, 1);
            assert_eq!(serde_json::to_value(sequence).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<Sequence>(expected.into()).unwrap(),
                sequence
            );
        }
    }
}
