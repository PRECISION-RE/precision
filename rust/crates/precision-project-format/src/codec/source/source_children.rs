use std::ops::{ControlFlow, Range};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{SourceChildResume, SourceMemberResume, SourcePosition, SourceShape};

use super::replay_string::ReplayString;
use super::replay_token::ReplayToken;
use super::source_cursor::SourceCursor;
use super::source_traversal::TokenWorkspace;
use super::{Expectation, SourceKind};
use crate::codec::{GrammarError, SourceError};

type NamedChild<'source> = Option<(ReplayString<'source>, usize)>;
pub(super) type StartedChild<'source> = (NamedChild<'source>, Range<usize>, Option<bool>);

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    SourceCursor<'_, 'source, 'workspace, 'resources, A>
{
    pub(super) fn visit_verified_members(
        &self,
        visitor: &mut dyn FnMut(NamedChild<'source>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        // The member reply is consumed by delivery. The boundary search
        // begins once its name and delivery position have retired.
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                Self::member_walk_reply_bytes(),
                size_of::<(&Self, &mut MemoryReservation<'_, '_, A>, usize, Expectation)>(),
                size_of::<&mut dyn FnMut(NamedChild<'_>, SourcePosition) -> ControlFlow<()>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let mut frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let walk = self.walk_verified_members(visitor, &mut frame);
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            walk
        }
    }

    fn walk_verified_members(
        &self,
        visitor: &mut dyn FnMut(NamedChild<'source>, SourcePosition) -> ControlFlow<()>,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> ControlFlow<()> {
        let mut offset = self.verified_child_start(SourceKind::Object)?;
        let mut expected = Expectation::KeyOrObjectEnd;
        loop {
            let started = self.scan_verified_member(
                offset,
                expected,
                expected == Expectation::KeyOrObjectEnd,
                Some(&mut *frame),
            )?;
            let Some((name, span, container)) = started else {
                return ControlFlow::Continue(());
            };
            self.traversal.checkpoint_at(span.start)?;
            visitor(name, SourcePosition::new(span.start))?;
            if self.traversal.failed() {
                return ControlFlow::Break(());
            }
            let next = self.finish_verified_child(
                span,
                container,
                Expectation::CommaOrObjectEnd,
                SourceKind::ObjectEnd,
            )?;
            let Some(next) = next else {
                return ControlFlow::Continue(());
            };
            offset = next;
            expected = Expectation::Key;
        }
    }

    pub(super) fn next_verified_member(
        &self,
        previous: Option<SourceMemberResume>,
    ) -> ControlFlow<(), Option<StartedChild<'source>>> {
        self.next_verified_member_at(self.offset, previous)
    }

    pub(super) fn next_verified_member_at(
        &self,
        object: usize,
        previous: Option<SourceMemberResume>,
    ) -> ControlFlow<(), Option<StartedChild<'source>>> {
        let (offset, expected, allow_end) = match previous {
            None => (
                self.verified_child_start_at(object, SourceKind::Object)?,
                Expectation::KeyOrObjectEnd,
                true,
            ),
            Some(previous) => {
                let container = previous.container.map(|shape| shape == SourceShape::Object);
                let Some(next) = self.finish_verified_child(
                    previous.start..previous.end,
                    container,
                    Expectation::CommaOrObjectEnd,
                    SourceKind::ObjectEnd,
                )?
                else {
                    return ControlFlow::Continue(None);
                };
                (next, Expectation::Key, false)
            }
        };
        self.scan_verified_member(offset, expected, allow_end, None)
    }

    pub(super) fn visit_verified_elements(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let position = size_of::<Option<SourceChildResume>>()
            .max(size_of::<ControlFlow<(), Option<SourceChildResume>>>())
            .max(size_of::<(SourceChildResume, SourcePosition)>());
        // Advancing consumes the previous position. The returned position
        // remains live through its original checkpoint and visitor.
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                position,
                size_of::<&mut dyn FnMut(SourcePosition) -> ControlFlow<()>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let walk = self.walk_verified_elements(visitor);
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            walk
        }
    }

    fn walk_verified_elements(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut previous = None;
        loop {
            let Some(element) = self.next_verified_element(previous.take())? else {
                return ControlFlow::Continue(());
            };
            self.traversal.checkpoint_at(element.start)?;
            visitor(SourcePosition::new(element.start))?;
            if self.traversal.failed() {
                return ControlFlow::Break(());
            }
            previous = Some(element);
        }
    }

    pub(super) fn next_verified_element(
        &self,
        previous: Option<SourceChildResume>,
    ) -> ControlFlow<(), Option<SourceChildResume>> {
        let (offset, expected, allow_end) = match previous {
            None => (
                self.verified_child_start(SourceKind::Array)?,
                Expectation::ValueOrArrayEnd,
                true,
            ),
            Some(previous) => {
                let container = previous.container.map(|shape| shape == SourceShape::Object);
                let Some(next) = self.finish_verified_child(
                    previous.start..previous.end,
                    container,
                    Expectation::CommaOrArrayEnd,
                    SourceKind::ArrayEnd,
                )?
                else {
                    return ControlFlow::Continue(None);
                };
                (next, Expectation::Value, false)
            }
        };
        self.with_verified_boundary(offset, expected, |span, kind| {
            if kind == SourceKind::ArrayEnd && allow_end {
                return ControlFlow::Continue(None);
            }
            let container = self.value_container(span.start, kind)?;
            ControlFlow::Continue(Some(SourceChildResume {
                start: span.start,
                end: span.end,
                container: container.map(|object| {
                    if object {
                        SourceShape::Object
                    } else {
                        SourceShape::Sequence
                    }
                }),
            }))
        })
    }

    fn verified_child_start(&self, opening: SourceKind) -> ControlFlow<(), usize> {
        self.verified_child_start_at(self.offset, opening)
    }

    #[expect(
        clippy::unreachable,
        reason = "the callers pass the container kinds only"
    )]
    fn verified_child_start_at(
        &self,
        offset: usize,
        opening: SourceKind,
    ) -> ControlFlow<(), usize> {
        let byte = match opening {
            SourceKind::Object => b'{',
            SourceKind::Array => b'[',
            _ => unreachable!("a child traversal begins at a container"),
        };
        if self.traversal.verified_punctuation_at(offset, byte)? {
            return ControlFlow::Continue(offset + 1);
        }
        self.with_verified_boundary(offset, Expectation::Value, |span, kind| {
            if kind != opening {
                let _ = self.invalid_token(span.start, Expectation::Value, kind);
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(span.end)
        })
    }

    #[expect(
        clippy::unreachable,
        reason = "a traversed child closes with a container delimiter"
    )]
    fn finish_verified_child(
        &self,
        span: Range<usize>,
        container: Option<bool>,
        separator: Expectation,
        closing: SourceKind,
    ) -> ControlFlow<(), Option<usize>> {
        let end = match container {
            Some(object) => self.traversal.finish_container(span, object)?,
            None => span.end,
        };
        if self.traversal.verified_punctuation_at(end, b',')? {
            return ControlFlow::Continue(Some(end + 1));
        }
        let closing_byte = match closing {
            SourceKind::ObjectEnd => b'}',
            SourceKind::ArrayEnd => b']',
            _ => unreachable!("a child traversal ends at a container delimiter"),
        };
        if self.traversal.verified_punctuation_at(end, closing_byte)? {
            return ControlFlow::Continue(None);
        }
        self.with_verified_boundary(end, separator, |span, kind| match kind {
            SourceKind::Comma => ControlFlow::Continue(Some(span.end)),
            kind if kind == closing => ControlFlow::Continue(None),
            other => {
                let _ = self.invalid_token(span.start, separator, other);
                ControlFlow::Break(())
            }
        })
    }

    fn with_verified_boundary<Output>(
        &self,
        offset: usize,
        expected: Expectation,
        select: impl FnOnce(Range<usize>, SourceKind) -> ControlFlow<(), Output>,
    ) -> ControlFlow<(), Output> {
        let bytes = self
            .traversal
            .token_kind_workspace_bytes()
            .and_then(|token| {
                // The tokenizer has returned before the span and kind are used
                // to choose the boundary. Both phases use the same reservation.
                let selection = precision_wire_model::checked_workspace_size(
                    0,
                    &[
                        size_of::<MemoryReservation<'_, '_, A>>(),
                        size_of::<(Range<usize>, SourceKind)>(),
                        size_of::<ControlFlow<(), Output>>(),
                    ],
                )?;
                precision_wire_model::checked_workspace_size(
                    token.max(selection),
                    &[size_of::<Expectation>(), size_of_val(&select)],
                )
            });
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                let _ = self.traversal.refuse(source.into());
                return ControlFlow::Break(());
            }
        };
        let result = match self.traversal.read_token_kind_in_frame(offset) {
            ControlFlow::Continue(Some((span, kind))) => select(span, kind),
            ControlFlow::Continue(None) => {
                let _ = self.invalid_token(offset, expected, SourceKind::End);
                ControlFlow::Break(())
            }
            ControlFlow::Break(()) => ControlFlow::Break(()),
        };
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            result
        }
    }

    fn member_scan_reply_bytes() -> usize {
        // The first token moves its name into the later read. Only that
        // name and the current boundary remain during separator/value reads.
        let head = size_of::<ControlFlow<(), (Range<usize>, ReplayToken<'_>)>>();
        let boundary =
            size_of::<NamedChild<'_>>() + size_of::<ControlFlow<(), (Range<usize>, SourceKind)>>();
        head.max(boundary)
            .max(size_of::<ControlFlow<(), Option<StartedChild<'source>>>>())
    }

    fn member_walk_reply_bytes() -> usize {
        let receiving = size_of::<ControlFlow<(), Option<StartedChild<'_>>>>();
        let delivering = size_of::<(StartedChild<'_>, SourcePosition)>();
        let advancing = size_of::<(Range<usize>, Option<bool>, SourceKind, Expectation)>()
            + size_of::<Option<usize>>()
            + size_of::<Option<super::grammar::ContainerResume>>();
        receiving.max(delivering).max(advancing)
    }

    fn scan_verified_member(
        &self,
        offset: usize,
        expected: Expectation,
        allow_end: bool,
        owner: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> ControlFlow<(), Option<StartedChild<'source>>> {
        if let Some(owner) = owner {
            // The walk's reply is still empty when the scanner starts.
            // Retire the scan's extra state before invoking the visitor.
            let admission = size_of::<(
                Result<(), A::Error>,
                Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
            )>();
            let scanning = Self::member_scan_reply_bytes().max(admission)
                + size_of::<TokenWorkspace<'_, '_, '_, A>>()
                + size_of::<(&mut MemoryReservation<'_, '_, A>, usize, Expectation, bool)>();
            let additional = scanning.saturating_sub(Self::member_walk_reply_bytes()) as u64;
            let scope = match self
                .traversal
                .borrow_token_workspace(owner, additional, offset)
            {
                Ok(ControlFlow::Continue(scope)) => scope,
                Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                Err(source) => return self.traversal.refuse(source.into()).map_continue(|()| None),
            };
            let scanned = self.read_verified_member(offset, expected, allow_end, &mut *scope.owner);
            drop(scope);
            return if self.traversal.failed() {
                ControlFlow::Break(())
            } else {
                scanned
            };
        }
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                Self::member_scan_reply_bytes(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<&mut MemoryReservation<'_, '_, A>>(),
                size_of::<(&Self, usize, Expectation, bool)>(),
            ],
        );
        let mut frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                let _ = self.traversal.refuse(source.into());
                return ControlFlow::Break(());
            }
        };
        let scanned = self.read_verified_member(offset, expected, allow_end, &mut frame);
        drop(frame);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            scanned
        }
    }

    fn read_verified_member(
        &self,
        offset: usize,
        expected: Expectation,
        allow_end: bool,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> ControlFlow<(), Option<StartedChild<'source>>> {
        let (head_span, head) =
            self.required_token(offset, expected, frame, std::convert::identity)?;
        if head.kind() == SourceKind::ObjectEnd && allow_end {
            return ControlFlow::Continue(None);
        }
        let name = match head {
            ReplayToken::Original(justjson::parser::Token::String(name)) => {
                ReplayString::Original(name)
            }
            ReplayToken::Checked(justjson::CheckedToken::String(name)) => {
                ReplayString::Checked(name)
            }
            other => {
                let _ = self.invalid_token(head_span.start, expected, other.kind());
                return ControlFlow::Break(());
            }
        };
        let (colon_span, colon) =
            self.required_token(head_span.end, Expectation::Colon, frame, |token| {
                token.kind()
            })?;
        if colon != SourceKind::Colon {
            return self
                .invalid_token(colon_span.start, Expectation::Colon, colon)
                .map_continue(|()| None);
        }
        let (value_span, value_kind) =
            self.required_token(colon_span.end, Expectation::Value, frame, |token| {
                token.kind()
            })?;
        let container = self.value_container(value_span.start, value_kind)?;
        ControlFlow::Continue(Some((Some((name, head_span.start)), value_span, container)))
    }

    fn value_container(
        &self,
        offset: usize,
        value_kind: SourceKind,
    ) -> ControlFlow<(), Option<bool>> {
        let container = match value_kind {
            SourceKind::Object => Some(true),
            SourceKind::Array => Some(false),
            SourceKind::Null | SourceKind::Boolean | SourceKind::Number | SourceKind::String => {
                None
            }
            other => {
                let _ = self.invalid_token(offset, Expectation::Value, other);
                return ControlFlow::Break(());
            }
        };
        ControlFlow::Continue(container)
    }

    fn required_token<Projected>(
        &self,
        offset: usize,
        expected: Expectation,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
        project: impl FnOnce(ReplayToken<'source>) -> Projected,
    ) -> ControlFlow<(), (Range<usize>, Projected)> {
        if let Some(token) = self
            .traversal
            .read_token_with_residency(offset, frame, project)?
        {
            ControlFlow::Continue(token)
        } else {
            let _ = self.invalid_token(offset, expected, SourceKind::End);
            ControlFlow::Break(())
        }
    }

    fn invalid_token(
        &self,
        offset: usize,
        expected: Expectation,
        found: SourceKind,
    ) -> ControlFlow<()> {
        self.traversal.refuse(SourceError::from(
            GrammarError::builder()
                .offset(offset)
                .expected(expected)
                .found(found)
                .build(),
        ))
    }
}
