use std::num::ParseIntError;
use std::ops::ControlFlow;
use std::str::FromStr;

use super::DecimalSourceError;
use crate::DecimalText;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelVisitor, Projection,
    SourceConstruction, SourceModel,
};

impl<T: itoa::Integer + std::fmt::Debug + FromStr<Err = ParseIntError>> BufferedSourceModel
    for DecimalText<T>
{
    type Error = DecimalSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl<T: itoa::Integer + std::fmt::Debug + FromStr<Err = ParseIntError>> BufferedSourceConstruction
    for DecimalText<T>
{
    type Value = T;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), T>, DecimalSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use precision_wire_model::{
        BufferedSourceError, BufferedSourceModel, Projection, SourceNode, SourceValue,
        SourceVisitor, WireNode, WireText, acquire_source, project,
    };
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct Text<'source>(&'source str);
    impl SourceValue for Text<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            visitor(SourceNode::Text(WireText::Utf8(self.0)))
        }
        fn visit_buffered_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(self.visit_source_root(visitor))
        }
    }
    use crate::DecimalText;

    mod source_account {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/source_account.rs"
        ));
    }

    #[test]
    fn buffered_strict_decimal_retains_native128_text_conversion() {
        for spelling in [
            "-170141183460469231731687303715884105728",
            "0",
            "170141183460469231731687303715884105727",
        ] {
            let account = source_account::SourceAccount::default();
            let context = precision_wire_model::SourceContext::charged(&account);
            let mut effects = 0;
            let outcome = acquire_source(&Text(spelling), &mut |source| {
                let operation = precision_wire_model::ModelOperation::raw(&context);
                DecimalText::<i128>::with_buffered_source(&operation, source, &mut |value| {
                    assert_eq!(
                        project(value, &mut |node| {
                            let WireNode::Text(text) = node else {
                                panic!("strict decimal text")
                            };
                            assert_eq!(
                                text.try_equals(spelling).unwrap(),
                                std::ops::ControlFlow::Continue(true)
                            );
                            effects += 1;
                            ControlFlow::Continue(())
                        })
                        .unwrap(),
                        Projection::Completed
                    );
                    ControlFlow::Continue(())
                })
                .unwrap()
                .into()
            })
            .unwrap();
            assert_eq!(outcome, Projection::Completed);
            assert_eq!(effects, 1);
            assert_eq!(account.retained(), 0);
        }
    }
}
