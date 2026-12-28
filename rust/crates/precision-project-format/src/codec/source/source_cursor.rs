use std::fmt;
use std::ops::ControlFlow;

use justjson::parser::Token;
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    ProjectionError, SourceNode, SourceValue, SourceVisitor, WireText, source_object_root,
    source_sequence_root,
};

use super::buffered::{SourceRepresentation, buffered_number_workspace_bytes};
use super::checked_number_source::CheckedNumberSource;
use super::checked_source_text::CheckedSourceText;
use super::replay_token::ReplayToken;
use super::source_traversal::SourceTraversal;
use super::{SourceKind, SourceText};

#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct SourceCursor<
    'scope,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) traversal: &'scope SourceTraversal<'source, 'workspace, 'resources, A>,
    pub(super) offset: usize,
    #[builder(default)]
    pub(super) consumed_depth: usize,
    #[builder(default)]
    pub(super) representation: super::buffered::SourceRepresentation,
    #[builder(name = residency)]
    _residency: precision_resource_bounds::MemoryReservation<'workspace, 'resources, A>,
}

impl<'scope, 'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    SourceCursor<'scope, 'source, 'workspace, 'resources, A>
{
    pub(super) fn new(
        traversal: &'scope SourceTraversal<'source, 'workspace, 'resources, A>,
        offset: usize,
    ) -> Result<ControlFlow<(), Self>, precision_wire_model::ProjectionError> {
        let ControlFlow::Continue(residency) =
            traversal.reserve(size_of::<Self>() as u64, offset)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(
            Self::builder()
                .traversal(traversal)
                .offset(offset)
                .residency(residency)
                .build(),
        ))
    }
}

impl<A: ResourceAdmission + ?Sized> fmt::Debug for SourceCursor<'_, '_, '_, '_, A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceCursor")
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> SourceCursor<'_, '_, '_, '_, A> {
    fn deliver_token(
        &self,
        token: ReplayToken<'_>,
        offset: usize,
        representation: super::buffered::SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let token = match token {
            ReplayToken::Original(token) => token,
            ReplayToken::Checked(token) => {
                return self.deliver_checked_token(token, offset, representation, visitor);
            }
        };
        match token {
            Token::Null => visitor(SourceNode::Null),
            Token::Bool(value) => visitor(SourceNode::Boolean(value)),
            Token::Number(value) => match representation {
                super::buffered::SourceRepresentation::Direct => {
                    visitor(SourceNode::Number(value.source()))
                }
                super::buffered::SourceRepresentation::Buffered => {
                    super::buffered::buffered_number_root(value.source(), visitor)
                }
            },
            Token::String(value) => {
                let text = SourceText::from_token(value);
                visitor(SourceNode::Text(text.wire_text()))
            }
            Token::Array => self.deliver_container(false, offset, visitor),
            Token::Object => self.deliver_container(true, offset, visitor),
            Token::ArrayEnd | Token::ObjectEnd | Token::Colon | Token::Comma => {
                self.traversal.refuse(
                    crate::codec::SourceStructureError::NonValueToken {
                        offset,
                        found: super::SourceKind::from(&token),
                    }
                    .into(),
                )
            }
        }
    }

    fn deliver_checked_token(
        &self,
        token: justjson::CheckedToken<'_>,
        offset: usize,
        representation: super::buffered::SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let checkpoint = || self.traversal.checkpoint_at(offset);
        match token {
            justjson::CheckedToken::Null => visitor(SourceNode::Null),
            justjson::CheckedToken::Bool(value) => visitor(SourceNode::Boolean(value)),
            justjson::CheckedToken::Number(number) => {
                let source = super::checked_number_source::CheckedNumberSource {
                    number,
                    offset,
                    checkpoint: &checkpoint,
                };
                match representation {
                    super::buffered::SourceRepresentation::Direct => {
                        visitor(SourceNode::NumberView(&source))
                    }
                    super::buffered::SourceRepresentation::Buffered => {
                        super::buffered::checked_buffered_number_root(source, visitor)
                    }
                }
            }
            justjson::CheckedToken::String(text) => {
                let text = super::checked_source_text::CheckedSourceText {
                    text,
                    checkpoint: &checkpoint,
                };
                visitor(SourceNode::Text(WireText::Characters(&text)))
            }
            justjson::CheckedToken::Array => self.deliver_container(false, offset, visitor),
            justjson::CheckedToken::Object => self.deliver_container(true, offset, visitor),
            token => self.traversal.refuse(
                crate::codec::SourceStructureError::NonValueToken {
                    offset,
                    found: super::SourceKind::from(&token),
                }
                .into(),
            ),
        }
    }

    pub(super) fn deliver_container(
        &self,
        object: bool,
        offset: usize,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let scope_bytes = if object {
            size_of::<precision_wire_model::SourceObject<'_>>()
        } else {
            size_of::<precision_wire_model::SourceSequence<'_>>()
        };
        let setup = size_of::<
            Result<
                ControlFlow<(), precision_resource_bounds::MemoryReservation<'_, '_, A>>,
                precision_wire_model::ProjectionError,
            >,
        >();
        let bytes = scope_bytes
            .saturating_add(size_of::<SourceNode<'_>>())
            .saturating_add(size_of::<ControlFlow<()>>())
            .saturating_add(size_of::<
                precision_resource_bounds::MemoryReservation<'_, '_, A>,
            >())
            .saturating_add(setup);
        let mut frame = match self
            .traversal
            .reserve(u64::try_from(bytes).unwrap_or(u64::MAX), offset)
        {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let retired = frame.shrink(setup as u64);
        debug_assert!(retired);
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        }
        let outcome = if object {
            source_object_root(self, visitor)
        } else {
            source_sequence_root(self, visitor)
        };
        drop(frame);
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => outcome,
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => self.traversal.refuse(source.into()),
        }
    }
}

impl<A: ResourceAdmission + ?Sized> SourceValue for SourceCursor<'_, '_, '_, '_, A> {
    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        Ok(
            self.visit_root_representation(
                super::buffered::SourceRepresentation::Buffered,
                visitor,
            ),
        )
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        if matches!(
            self.representation,
            super::buffered::SourceRepresentation::Buffered
        ) {
            if self.traversal.checkpoint_at(self.offset).is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(self.visit_source_root(visitor));
        }
        if self
            .traversal
            .acquire_buffered(self.offset, self.consumed_depth)
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(mut cursor) = SourceCursor::new(self.traversal, self.offset)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        cursor.consumed_depth = self.consumed_depth;
        cursor.representation = super::buffered::SourceRepresentation::Buffered;
        Ok(cursor.visit_source_root(visitor))
    }

    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.visit_root_representation(self.representation, visitor)
    }
}

impl<A: ResourceAdmission + ?Sized> SourceCursor<'_, '_, '_, '_, A> {
    fn visit_root_representation(
        &self,
        representation: super::buffered::SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        use super::replay_event::ReplayEvent;
        use precision_wire_model::ProjectionError;

        if self.traversal.verified_document {
            return self.visit_verified_root(self.offset, representation, visitor);
        }
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<ReplayEvent<'_>>>(),
                size_of::<ReplayEvent<'_>>(),
                size_of::<&mut Option<ReplayEvent<'_>>>(),
                size_of::<&mut SourceVisitor<'_>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let mut root = None;
        let _ = self.traversal.replay(self.offset, &mut |event| {
            root = Some(event);
            ControlFlow::Break(())
        });
        if self.traversal.failed() {
            return ControlFlow::Break(());
        }
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        }
        let Some(root) = root else {
            return self.traversal.refuse(ProjectionError::ZeroRoot.into());
        };
        let outcome = self.deliver_token(root.token, root.span.start, representation, visitor);
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }

    pub(super) fn visit_verified_scalar_position(
        &self,
        position: precision_wire_model::SourcePosition,
        representation: super::buffered::SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> Option<ControlFlow<()>> {
        let offset = position.value();
        self.traversal
            .verified_scalar_kind(offset)
            .map(|kind| self.visit_verified_scalar_root(offset, kind, representation, visitor))
    }

    fn visit_verified_root(
        &self,
        offset: usize,
        representation: super::buffered::SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        type RootToken<'source> = Option<(Range<usize>, ReplayToken<'source>)>;
        use std::ops::Range;

        if let Some(kind) = self.traversal.verified_scalar_kind(offset) {
            return self.visit_verified_scalar_root(offset, kind, representation, visitor);
        }
        let resident = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ReplayToken<'_>>(),
                size_of::<usize>(),
                size_of::<&mut SourceVisitor<'_>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            ],
        );
        // The admission result is consumed before the tokenizer's return slot is used.
        let setup = size_of::<ControlFlow<(), RootToken<'_>>>().max(size_of::<
            Result<
                ControlFlow<(), precision_resource_bounds::MemoryReservation<'_, '_, A>>,
                precision_wire_model::ProjectionError,
            >,
        >());
        let setup = match precision_wire_model::checked_workspace_size(0, &[setup]) {
            Ok(setup) => setup,
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let grant = resident.and_then(|bytes| {
            let bytes = bytes
                .checked_add(setup)
                .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?;
            self.traversal.reserve(bytes, offset)
        });
        let mut frame = match grant {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        // The document's grammar was checked against these immutable bytes. Only the
        // root token and its location need to survive into delivery.
        let (offset, token) = {
            let Some((span, token)) = self.traversal.read_token(offset)? else {
                return self
                    .traversal
                    .refuse(precision_wire_model::ProjectionError::ZeroRoot.into());
            };
            (span.start, token)
        };
        let retired = frame.shrink(setup);
        debug_assert!(retired);
        #[expect(
            clippy::single_match_else,
            reason = "containers and scalars are two arms of equal standing"
        )]
        let outcome = match token.kind() {
            kind @ (super::SourceKind::Array | super::SourceKind::Object) => {
                // The view owns the container. Keep the offset and callback
                // admitted until it returns, and retire the consumed token.
                let retired = frame.shrink(size_of::<ReplayToken<'_>>() as u64);
                debug_assert!(retired);
                self.traversal.checkpoint_at(offset)?;
                self.deliver_container(kind == super::SourceKind::Object, offset, visitor)
            }
            _ => {
                self.traversal.checkpoint_at(offset)?;
                self.deliver_token(token, offset, representation, visitor)
            }
        };
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }

    pub(super) fn visit_verified_scalar_root(
        &self,
        offset: usize,
        kind: SourceKind,
        representation: SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if matches!(kind, SourceKind::String) && !self.traversal.has_replay_checkpoint() {
            if let Some(outcome) = self.traversal.visit_verified_plain_text(offset, visitor) {
                return outcome;
            }
            // String delivery has no numeric representation to carry into the fallback.
            return self.visit_verified_scalar_with_lexer(
                offset,
                SourceKind::String,
                SourceRepresentation::Direct,
                visitor,
            );
        }
        self.visit_verified_scalar_with_lexer(offset, kind, representation, visitor)
    }

    fn visit_verified_scalar_with_lexer(
        &self,
        offset: usize,
        kind: SourceKind,
        representation: SourceRepresentation,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        type Frame<'workspace, 'resources, Admission> =
            precision_resource_bounds::MemoryReservation<'workspace, 'resources, Admission>;
        type Token<'source> = (std::ops::Range<usize>, ReplayToken<'source>);
        let workspace = self.traversal.token_workspace_bytes().and_then(|parser| {
            let call = precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<&Self>(),
                    size_of::<usize>(),
                    size_of::<SourceRepresentation>(),
                    size_of::<SourceKind>(),
                    size_of::<&mut SourceVisitor<'_>>(),
                ],
            )?;
            let checked = self.traversal.has_replay_checkpoint();
            let value = match (kind, representation, checked) {
                (SourceKind::String, _, true) => size_of::<CheckedSourceText<'_, '_>>(),
                (SourceKind::String, _, false) => size_of::<SourceText<'_>>(),
                (SourceKind::Number, SourceRepresentation::Buffered, _) => {
                    buffered_number_workspace_bytes(checked)
                }
                (SourceKind::Number, SourceRepresentation::Direct, true) => {
                    size_of::<CheckedNumberSource<'_, '_>>()
                }
                _ => 0,
            };
            let checkpoint = if checked {
                size_of::<(&Self, usize)>()
            } else {
                0
            };
            let delivery = precision_wire_model::checked_workspace_size(
                0,
                &[
                    (value + checkpoint + size_of::<SourceNode<'_>>()).max(size_of::<Token<'_>>()),
                    size_of::<ControlFlow<()>>(),
                    size_of::<Frame<'_, '_, A>>(),
                ],
            )?;
            let admission = precision_wire_model::checked_workspace_size(
                0,
                &[size_of::<
                    Result<ControlFlow<(), Frame<'_, '_, A>>, ProjectionError>,
                >()],
            )?;
            // The tokenizer already includes its original replay result. Its
            // storage and the invocation result are retired before delivery.
            let preparation = precision_wire_model::checked_workspace_size(
                parser.max(admission),
                &[size_of::<u64>()],
            )?;
            let phase = preparation.max(delivery);
            let peak = call
                .checked_add(phase)
                .ok_or(ProjectionError::WorkspaceSizeOverflow)?;
            Ok((peak, phase - delivery))
        });
        let (peak, retired) = match workspace {
            Ok(workspace) => workspace,
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let mut frame = match self.traversal.reserve(peak, offset) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let Some((span, token)) = self.traversal.read_token_in_frame(offset)? else {
            return self.traversal.refuse(ProjectionError::ZeroRoot.into());
        };
        let released = frame.shrink(retired);
        debug_assert!(released);
        self.traversal.checkpoint_at(span.start)?;
        let outcome = self.deliver_token(token, span.start, representation, visitor);
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }
}

#[cfg(test)]
mod structure_tests {
    use super::{SourceCursor, SourceTraversal};
    use crate::codec::{SourceDocument, SourceError, SourceKind, SourceStructureError};
    use justjson::parser::Token;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::{Projection, SourceNode};
    use std::error::Error;
    use std::ops::ControlFlow;

    #[test]
    fn reused_element_root_checks_the_original_position_before_model_effects() {
        use precision_wire_model::{SourceProvider, SourceSequenceProvider};
        use std::cell::Cell;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let delivered = Cell::new(false);
        let checkpoint = || {
            if delivered.get() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        precision_wire_model::with_typed_failure_scope(|capture| {
            let ControlFlow::Continue(traversal) =
                SourceTraversal::new_checked(b"[ 7]", &memory, 0, capture, &checkpoint).unwrap()
            else {
                panic!("unexpected source stop")
            };
            let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
                panic!("unexpected source stop")
            };
            assert!(cursor.can_reuse_delivered_element_root());
            let mut effects = 0;
            let outcome = cursor.visit_element_positions(&mut |position| {
                cursor.visit_source_position(position, &mut |_| {
                    delivered.set(true);
                    if cursor
                        .checkpoint_delivered_element_root(position)
                        .is_break()
                    {
                        return ControlFlow::Break(());
                    }
                    effects += 1;
                    ControlFlow::Continue(())
                })
            });
            assert!(outcome.is_break());
            assert!(delivered.get());
            assert_eq!(effects, 0);
            assert_eq!(traversal.checkpoint_offset(), Some(2));
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap();
    }

    #[test]
    fn a_verified_scalar_occurrence_lends_only_its_token_frame() {
        use precision_wire_model::{SourcePosition, SourceProvider, SourceValue};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bytes = b"[true]";
        let _document = SourceDocument::parse(bytes, &memory).unwrap();
        let ControlFlow::Continue(mut traversal) =
            SourceTraversal::new(bytes, &memory, 0, None).unwrap()
        else {
            panic!("unexpected source stop")
        };
        traversal.verified_document = true;

        let mut retained = [0; 2];
        for (index, offset) in [1, 0].into_iter().enumerate() {
            let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, offset).unwrap()
            else {
                panic!("unexpected cursor stop")
            };
            let before = memory.retained_bytes();
            let mut deliver = |node: SourceNode<'_>| {
                assert!(matches!(node, SourceNode::Boolean(true)));
                retained[index] = memory.retained_bytes() - before;
                ControlFlow::Continue(())
            };
            let outcome = if offset == 0 {
                cursor.visit_source_position(SourcePosition::new(1), &mut deliver)
            } else {
                cursor.visit_source_root(&mut deliver)
            };
            assert!(outcome.is_continue());
            assert_eq!(memory.retained_bytes(), before);
        }
        assert!(retained[0] > 0);
        assert_eq!(retained[0], retained[1]);
    }

    #[test]
    fn replay_cursor_refusal_keeps_the_original_offset_and_live_outer_state() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use precision_wire_model::SourceProvider;
        let traversal_bytes = size_of::<SourceTraversal<'_, '_, '_, ResourceBounds>>() as u64;
        let cursor_bytes = size_of::<SourceCursor<'_, '_, '_, '_, ResourceBounds>>() as u64;
        let limit = traversal_bytes + cursor_bytes;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(traversal) =
            SourceTraversal::new(b"7", &memory, 0, None).unwrap()
        else {
            panic!("unexpected source stop");
        };
        let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
            panic!("unexpected source stop");
        };
        let mut effects = 0;
        assert!(
            cursor
                .visit_source_position(precision_wire_model::SourcePosition::new(0), &mut |_| {
                    effects += 1;
                    ControlFlow::Continue(())
                })
                .is_break()
        );
        assert_eq!(effects, 0);
        assert_eq!(memory.retained_bytes(), limit);
        assert!(
            matches!(traversal.failure.borrow_mut().take(), Some(SourceError::Admission {
            offset: 0,
            source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
        }) if actual == limit && attempted == limit + cursor_bytes)
        );
        drop(cursor);
        assert_eq!(memory.retained_bytes(), traversal_bytes);
        drop(traversal);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn container_scope_is_admitted_before_object_or_sequence_delivery() {
        use precision_resource_bounds::{MemoryReservation, ResourceBound, ResourceBoundError};
        use precision_wire_model::{ProjectionError, SourceObject, SourceSequence};

        let traversal_bytes = size_of::<SourceTraversal<'_, '_, '_, ResourceBounds>>() as u64;
        let cursor_bytes = size_of::<SourceCursor<'_, '_, '_, '_, ResourceBounds>>() as u64;
        for object in [false, true] {
            let scope_bytes = if object {
                size_of::<SourceObject<'_>>()
            } else {
                size_of::<SourceSequence<'_>>()
            };
            let delivery_bytes = (scope_bytes
                + size_of::<SourceNode<'_>>()
                + size_of::<ControlFlow<()>>()
                + size_of::<MemoryReservation<'_, '_, ResourceBounds>>())
                as u64;
            let setup_bytes = size_of::<
                Result<ControlFlow<(), MemoryReservation<'_, '_, ResourceBounds>>, ProjectionError>,
            >() as u64;
            let frame_bytes = delivery_bytes + setup_bytes;
            for (accepted, checked) in [(false, false), (true, false), (false, true), (true, true)]
            {
                let limit = traversal_bytes + cursor_bytes + frame_bytes - u64::from(!accepted);
                let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
                let memory = ScopedMemory::new(&bounds);
                let ControlFlow::Continue(traversal) =
                    SourceTraversal::new(b"null", &memory, 0, None).unwrap()
                else {
                    panic!("unexpected source stop")
                };
                let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap()
                else {
                    panic!("unexpected source stop")
                };
                let mut effects = 0;
                let token = match (object, checked) {
                    (false, false) => super::ReplayToken::Original(Token::Array),
                    (true, false) => super::ReplayToken::Original(Token::Object),
                    (false, true) => super::ReplayToken::Checked(justjson::CheckedToken::Array),
                    (true, true) => super::ReplayToken::Checked(justjson::CheckedToken::Object),
                };
                let outcome = cursor.deliver_token(
                    token,
                    7,
                    super::super::buffered::SourceRepresentation::Direct,
                    &mut |node| {
                        effects += 1;
                        assert_eq!(
                            memory.retained_bytes(),
                            traversal_bytes + cursor_bytes + delivery_bytes
                        );
                        assert!(matches!(
                            (object, node),
                            (true, SourceNode::Object(_)) | (false, SourceNode::Sequence(_))
                        ));
                        ControlFlow::Continue(())
                    },
                );
                if accepted {
                    assert!(outcome.is_continue());
                    assert_eq!(effects, 1);
                } else {
                    assert!(outcome.is_break());
                    assert_eq!(effects, 0);
                    assert!(
                        matches!(traversal.failure.borrow_mut().take(), Some(SourceError::Admission {
                        offset: 7,
                        source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                    }) if actual == limit && attempted == limit + 1)
                    );
                }
                assert_eq!(memory.retained_bytes(), traversal_bytes + cursor_bytes);
                drop(cursor);
                drop(traversal);
                assert_eq!(memory.retained_bytes(), 0);
            }
        }
    }

    #[test]
    fn private_non_value_delivery_refuses_before_effects_and_keeps_the_exact_cause() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for token in [
            Token::ArrayEnd,
            Token::ObjectEnd,
            Token::Colon,
            Token::Comma,
        ] {
            let found = SourceKind::from(&token);
            let ControlFlow::Continue(traversal) =
                SourceTraversal::new(b"null", &memory, 0, None).unwrap()
            else {
                panic!("unexpected source stop");
            };
            let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
                panic!("unexpected source stop");
            };
            let mut effects = 0;
            assert!(
                cursor
                    .deliver_token(
                        super::ReplayToken::Original(token),
                        7,
                        super::super::buffered::SourceRepresentation::Direct,
                        &mut |_| {
                            effects += 1;
                            ControlFlow::Continue(())
                        }
                    )
                    .is_break()
            );
            assert_eq!(effects, 0);
            let error = traversal.failure.borrow_mut().take().unwrap();
            assert!(
                matches!(error, SourceError::Structure(SourceStructureError::NonValueToken { offset: 7, found: actual }) if actual == found)
            );
            assert_eq!(
                error
                    .source()
                    .unwrap()
                    .downcast_ref::<SourceStructureError>(),
                Some(&SourceStructureError::NonValueToken { offset: 7, found })
            );
        }
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let mut effects = 0;
        assert_eq!(
            document
                .project(&mut |_, node| {
                    assert!(matches!(node, SourceNode::Null));
                    effects += 1;
                    ControlFlow::Continue(())
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects, 1);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
