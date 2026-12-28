use std::{cell::RefCell, ops::ControlFlow};

use precision_types::TypeId;
use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireValue, visit_child_in,
};

use super::error::ContentProjectionError;
use crate::claims::claim_content::ClaimContentSourceError;
use crate::{DataTypeAssertion, FactValue};

/// Borrowed Content record with its semantic wrapper and anchor normalization.
pub(super) struct NormalizedContent<'value, 'scope> {
    pub(super) wire: &'value dyn WireValue,
    pub(super) context: precision_wire_model::SourceContext<'scope>,
    pub(super) capture: &'scope precision_wire_model::TypedFailureCapture,
    pub(super) normalized_type: Option<TypeId>,
    pub(super) omit_anchor: bool,
    pub(super) failure: &'scope RefCell<Option<ClaimContentSourceError>>,
}

impl std::fmt::Debug for NormalizedContent<'_, '_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NormalizedContent")
            .finish_non_exhaustive()
    }
}

impl WireValue for NormalizedContent<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.wire.visit_root(&mut |node| match node {
            WireNode::Object(object) => {
                let view = NormalizedContentObject {
                    object,
                    context: self.context,
                    capture: self.capture,
                    normalized_type: self.normalized_type,
                    omit_anchor: self.omit_anchor,
                    failure: self.failure,
                };
                visitor(WireNode::Object(&view))
            }
            other => visitor(other),
        })
    }
}

/// Normalized members of the declared Content object.
struct NormalizedContentObject<'value, 'scope> {
    object: &'value dyn WireObject,
    context: precision_wire_model::SourceContext<'scope>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    normalized_type: Option<TypeId>,
    omit_anchor: bool,
    failure: &'scope RefCell<Option<ClaimContentSourceError>>,
}

/// Simultaneously resident normalized value and member views.
pub(super) const NORMALIZED_VIEW_BYTES: u64 = (std::mem::size_of::<NormalizedContent<'_, '_>>()
    + std::mem::size_of::<NormalizedContentObject<'_, '_>>())
    as u64;

impl std::fmt::Debug for NormalizedContentObject<'_, '_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NormalizedContentObject")
            .finish_non_exhaustive()
    }
}

impl WireObject for NormalizedContentObject<'_, '_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        self.object.visit_members(&mut |name, node| {
            if self.omit_anchor && self.matches(name, "anchor")? {
                return ControlFlow::Continue(());
            }
            if self.matches(name, "value")?
                && let Some(type_id) = self.normalized_type
            {
                let value = FactValue::DataType {
                    assertion: DataTypeAssertion::Type { type_id },
                };
                visit_child_in(&self.context, &value, &mut |node| visitor(name, node))
            } else {
                visitor(name, node)
            }
        })
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        self.object.visit_represented_members(&mut |name, value| {
            if self.omit_anchor && self.matches(name, "anchor")? {
                return ControlFlow::Continue(());
            }
            if self.matches(name, "value")?
                && let Some(type_id) = self.normalized_type
            {
                let project = |root: &mut NodeVisitor<'_>| {
                    match precision_wire_model::projection_checkpoint() {
                        Ok(ControlFlow::Continue(())) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => {
                            self.capture.retain_failure(
                                self.failure,
                                || ContentProjectionError::from(source).into(),
                                |source| ContentProjectionError::from(source).into(),
                            );
                            return ControlFlow::Break(());
                        }
                    }
                    let reservation = self.context.reserve(
                        1,
                        (std::mem::size_of::<FactValue>()
                            + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
                            as u64,
                    );
                    match precision_wire_model::projection_checkpoint() {
                        Ok(ControlFlow::Continue(())) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => {
                            self.capture.retain_failure(
                                self.failure,
                                || ContentProjectionError::from(source).into(),
                                |source| ContentProjectionError::from(source).into(),
                            );
                            return ControlFlow::Break(());
                        }
                    }
                    let _reservation = match reservation {
                        Ok(grant) => grant,
                        Err(source) => {
                            self.capture.retain_failure(
                                self.failure,
                                || ContentProjectionError::from(source).into(),
                                |source| ContentProjectionError::from(source).into(),
                            );
                            return ControlFlow::Break(());
                        }
                    };
                    let value = FactValue::DataType {
                        assertion: DataTypeAssertion::Type { type_id },
                    };
                    visit_child_in(&self.context, &value, root)
                };
                precision_wire_model::visit_represented_value(
                    &self.context,
                    name,
                    self.capture,
                    self.failure,
                    |source| ContentProjectionError::from(source).into(),
                    |source| ContentProjectionError::from(source).into(),
                    project,
                    visitor,
                )
            } else {
                visitor(name, value)
            }
        })
    }
}

impl NormalizedContentObject<'_, '_> {
    fn matches(
        &self,
        name: precision_wire_model::WireText<'_>,
        expected: &str,
    ) -> ControlFlow<(), bool> {
        match name.try_equals(expected) {
            Ok(flow) => flow,
            Err(source) => {
                self.capture.retain_failure(
                    self.failure,
                    || ContentProjectionError::from(source).into(),
                    |source| ContentProjectionError::from(source).into(),
                );
                ControlFlow::Break(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{CharacterVisitor, ProjectionError, WireCharacters, WireText};

    #[derive(Debug)]
    struct EmptyObject;

    impl WireObject for EmptyObject {
        fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }

    #[derive(Debug)]
    struct InterruptedName;

    impl WireCharacters for InterruptedName {
        fn utf8_len(&self) -> usize {
            5
        }
        fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
            visitor('v')?;
            ControlFlow::Break(())
        }
    }

    #[test]
    fn normalized_name_retains_the_original_protocol_failure() {
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let object = NormalizedContentObject {
                object: &EmptyObject,
                context: precision_wire_model::SourceContext::refusing(),
                capture,
                normalized_type: None,
                omit_anchor: false,
                failure: &failure,
            };
            assert!(
                object
                    .matches(WireText::Characters(&InterruptedName), "value")
                    .is_break()
            );
            Err::<(), _>(failure.into_inner().expect("original name failure"))
        });
        assert!(matches!(
            result,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                ClaimContentSourceError::Projection(ContentProjectionError::Projection(
                    ProjectionError::ProducerStopped
                ))
            ))
        ));
    }
}
