use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ProjectionError, SourceMemberResume, SourceNode, SourceObjectProvider, SourcePosition,
    SourceShape, SourceValue, SourceVisitor, WireText, checked_workspace_size,
};

use super::SourceText;
use super::checked_source_text::checked_name_index;
use super::replay_event::ReplayEvent;
use super::replay_string::ReplayString;
use super::replay_token::ReplayToken;
use super::source_children::StartedChild;
use super::source_cursor::SourceCursor;

impl<A: ResourceAdmission + ?Sized> SourceCursor<'_, '_, '_, '_, A> {
    fn deliver_member_name(
        &self,
        (name, name_offset): (ReplayString<'_>, usize),
        child: SourcePosition,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        match name {
            ReplayString::Original(name) => {
                if let Some(text) = name.as_str() {
                    return visitor(WireText::Utf8(text), child);
                }
                let name = SourceText::from_token(name);
                visitor(WireText::Characters(&name), child)
            }
            ReplayString::Checked(name) => {
                let checkpoint = || self.traversal.checkpoint_at(name_offset);
                let name = super::checked_source_text::CheckedSourceText {
                    text: name,
                    checkpoint: &checkpoint,
                };
                visitor(WireText::Characters(&name), child)
            }
        }
    }

    fn deliver_member_event<'source>(
        &self,
        name: &mut Option<(ReplayString<'source>, usize)>,
        event: ReplayEvent<'source>,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if event.depth != 1 {
            return ControlFlow::Continue(());
        }
        if event.member_name {
            *name = match event.token {
                ReplayToken::Original(justjson::parser::Token::String(value)) => {
                    Some((ReplayString::Original(value), event.span.start))
                }
                ReplayToken::Checked(justjson::CheckedToken::String(value)) => {
                    Some((ReplayString::Checked(value), event.span.start))
                }
                _ => None,
            };
            return ControlFlow::Continue(());
        }
        match event.token.kind() {
            super::SourceKind::Null
            | super::SourceKind::Boolean
            | super::SourceKind::Number
            | super::SourceKind::String
            | super::SourceKind::Array
            | super::SourceKind::Object => {
                let Some((name, name_offset)) = name.take() else {
                    return self.traversal.refuse(
                        crate::codec::SourceStructureError::MissingMemberName {
                            offset: event.span.start,
                        }
                        .into(),
                    );
                };
                self.deliver_member_name(
                    (name, name_offset),
                    SourcePosition::new(event.span.start),
                    visitor,
                )
            }
            super::SourceKind::ArrayEnd
            | super::SourceKind::ObjectEnd
            | super::SourceKind::Colon
            | super::SourceKind::Comma
            | super::SourceKind::End => ControlFlow::Continue(()),
        }
    }

    fn select_verified_member(
        &self,
        offset: usize,
        expected: &str,
    ) -> ControlFlow<(), Option<(usize, bool)>> {
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<Option<SourceMemberResume>>(),
                size_of::<ControlFlow<(), Option<StartedChild<'_>>>>(),
                size_of::<(ReplayString<'_>, usize)>(),
                size_of::<Result<Option<usize>, ()>>(),
                size_of::<(&Self, &str, usize)>(),
                size_of::<std::str::Chars<'_>>(),
                size_of::<std::slice::Iter<'_, &str>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let _frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                let _ = self.traversal.refuse(source.into());
                return ControlFlow::Break(());
            }
        };
        let mut previous = None;
        while let Some((name, span, container)) = self.next_verified_member_at(offset, previous)? {
            let Some((name, name_offset)) = name else {
                let _ = self.traversal.refuse(
                    crate::codec::SourceStructureError::MissingMemberName { offset: span.start }
                        .into(),
                );
                return ControlFlow::Break(());
            };
            self.traversal.checkpoint_at(span.start)?;
            let matched = match name {
                ReplayString::Original(name) => name.decoded().eq(expected.chars()),
                ReplayString::Checked(name) => {
                    let Ok(index) =
                        checked_name_index(name, std::slice::from_ref(&expected), &|| {
                            self.traversal.checkpoint_at(name_offset)
                        })
                    else {
                        return ControlFlow::Break(());
                    };
                    index.is_some()
                }
            };
            if matched {
                return ControlFlow::Continue(Some((span.start, container == Some(true))));
            }
            previous = Some(SourceMemberResume {
                start: span.start,
                end: span.end,
                container: container.map(|object| {
                    if object {
                        SourceShape::Object
                    } else {
                        SourceShape::Sequence
                    }
                }),
            });
        }
        ControlFlow::Continue(None)
    }

    fn visit_checked_claim_text(
        &self,
        path: &[&str],
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<(), bool> {
        let Some(paths) = self.traversal.claim_texts_at(self.offset) else {
            return ControlFlow::Continue(false);
        };
        let Some((leaf, max_bytes)) = paths.text_position(path) else {
            return ControlFlow::Continue(false);
        };
        let scanning = super::ClaimTextPaths::plain_text_read_bytes();
        let bytes = checked_workspace_size(
            0,
            &[
                scanning,
                size_of::<SourceNode<'_>>(),
                size_of::<(&Self, SourcePosition, &mut SourceVisitor<'_>)>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let mut frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                return self
                    .traversal
                    .refuse(source.into())
                    .map_continue(|()| false);
            }
        };
        let Some(text) = paths.text_at(leaf, max_bytes) else {
            drop(frame);
            let offset = leaf.value();
            if self.traversal.verified_scalar_kind(offset) != Some(super::SourceKind::String) {
                return ControlFlow::Continue(false);
            }
            // The immutable declaration already identified this leaf. Replay its
            // decoded characters with the normal scalar cursor and original checkpoints.
            self.traversal.checkpoint_at(offset)?;
            self.visit_verified_scalar_root(
                offset,
                super::SourceKind::String,
                self.representation,
                visitor,
            )?;
            self.traversal.checkpoint_at(offset)?;
            return ControlFlow::Continue(true);
        };
        let node = SourceNode::Text(WireText::Utf8(text));
        let released = frame.shrink(scanning as u64);
        debug_assert!(released);
        self.traversal.checkpoint_at(leaf.value())?;
        visitor(node)?;
        self.traversal.checkpoint_at(leaf.value())?;
        ControlFlow::Continue(true)
    }

    fn visit_checked_producer(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let offset = position.value();
        let Some(depth) = self.consumed_depth.checked_add(1) else {
            return self
                .traversal
                .refuse(ProjectionError::WorkspaceSizeOverflow.into());
        };
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<Result<ControlFlow<(), Self>, ProjectionError>>(),
                size_of::<(usize, usize, &mut SourceVisitor<'_>)>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let mut selected = match Self::new(self.traversal, offset) {
            Ok(ControlFlow::Continue(cursor)) => cursor,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        selected.consumed_depth = depth;
        selected.representation = self.representation;
        drop(frame);
        self.traversal.checkpoint_at(offset)?;
        let outcome = selected.deliver_container(true, offset, visitor);
        if self.traversal.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }
}

impl<A: ResourceAdmission + ?Sized> SourceObjectProvider for SourceCursor<'_, '_, '_, '_, A> {
    fn can_step_members(&self) -> bool {
        self.traversal.verified_document
    }

    fn can_replay_member_paths(&self) -> bool {
        self.traversal.verified_document
    }

    fn has_observed_text_path(&self, path: &[&str]) -> bool {
        self.traversal.verified_document
            && self
                .traversal
                .claim_texts_at(self.offset)
                .is_some_and(|paths| paths.text_position(path).is_some())
    }

    fn visit_verified_member_path(
        &self,
        path: &[&str],
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        let Some((last, parents)) = path.split_last().filter(|_| self.can_replay_member_paths())
        else {
            return ControlFlow::Break(());
        };
        if path == ["producer"]
            && let Some(position) = self
                .traversal
                .claim_texts_at(self.offset)
                .and_then(super::ClaimTextPaths::producer_position)
        {
            return self.visit_checked_producer(position, visitor);
        }
        if self.visit_checked_claim_text(path, visitor)? {
            return ControlFlow::Continue(());
        }
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<(&[&str], &mut SourceVisitor<'_>)>(),
                size_of::<std::slice::Iter<'_, &str>>(),
                size_of::<ControlFlow<(), Option<(usize, bool)>>>(),
                size_of::<Result<ControlFlow<(), Self>, ProjectionError>>(),
                size_of::<usize>() * 2,
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        let offset = (|| {
            let mut offset = self.offset;
            for name in parents {
                let Some((next, true)) = self.select_verified_member(offset, name)? else {
                    return ControlFlow::Continue(None);
                };
                offset = next;
            }
            self.select_verified_member(offset, last)
        })()?;
        let Some((leaf, _)) = offset else {
            drop(frame);
            self.traversal.checkpoint_at(self.offset)?;
            visitor(SourceNode::Null)?;
            if self.has_observed_text_path(path) {
                self.traversal.checkpoint_at(self.offset)?;
            }
            return ControlFlow::Continue(());
        };
        let Some(depth) = self.consumed_depth.checked_add(path.len()) else {
            return self
                .traversal
                .refuse(ProjectionError::WorkspaceSizeOverflow.into());
        };
        let mut selected = match Self::new(self.traversal, leaf) {
            Ok(ControlFlow::Continue(cursor)) => cursor,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()),
        };
        selected.consumed_depth = depth;
        selected.representation = self.representation;
        drop(frame);
        self.traversal.checkpoint_at(leaf)?;
        selected.visit_source_root(visitor)?;
        if self.has_observed_text_path(path) {
            self.traversal.checkpoint_at(leaf)?;
        }
        ControlFlow::Continue(())
    }

    fn visit_next_member_position(
        &self,
        previous: Option<SourceMemberResume>,
        visit: &mut dyn FnMut(WireText<'_>, SourcePosition, SourceMemberResume) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if !self.can_step_members() {
            return ControlFlow::Break(());
        }
        let Some((name, span, container)) = self.next_verified_member(previous)? else {
            return ControlFlow::Continue(());
        };
        let position = SourcePosition::new(span.start);
        let Some(name) = name else {
            return self.traversal.refuse(
                crate::codec::SourceStructureError::MissingMemberName { offset: span.start }.into(),
            );
        };
        self.traversal.checkpoint_at(span.start)?;
        let resume = SourceMemberResume {
            start: span.start,
            end: span.end,
            container: container.map(|object| {
                if object {
                    SourceShape::Object
                } else {
                    SourceShape::Sequence
                }
            }),
        };
        self.deliver_member_name(name, position, &mut |name, position| {
            visit(name, position, resume)
        })
    }

    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if self.traversal.verified_document {
            return self.visit_verified_members(&mut |name, position| {
                let Some(name) = name else {
                    return self.traversal.refuse(
                        crate::codec::SourceStructureError::MissingMemberName {
                            offset: position.value(),
                        }
                        .into(),
                    );
                };
                self.deliver_member_name(name, position, visitor)
            });
        }
        let mut name = None;
        self.traversal.replay(self.offset, &mut |event| {
            self.deliver_member_event(&mut name, event, visitor)
        })
    }
}

#[cfg(test)]
mod structure_tests {
    use super::SourceCursor;
    use crate::codec::source::source_traversal::SourceTraversal;
    use crate::codec::{SourceDocument, SourceError, SourceEvent, SourceStructureError};
    use justjson::parser::Token;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::{Projection, SourceNode, try_project_local_source};
    use std::ops::ControlFlow;

    #[test]
    fn observed_claim_text_replays_only_original_leaves_and_stops_before_delivery() {
        use precision_wire_model::{SourceObjectProvider, with_typed_failure_scope};
        use std::{cell::Cell, convert::Infallible};

        let bytes = br#"{"attribution":{"author":"\u0061lice"},"detail":"a\tb","producer":{"name":"tool","version":"v1"},"value":{"name":"symbol"}}"#;
        let (paths, name, author) = observed_text_paths(bytes);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let stop = Cell::new(false);
        with_typed_failure_scope(|capture| {
            let check = || {
                if stop.get() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            let ControlFlow::Continue(mut traversal) =
                SourceTraversal::new_checked(bytes, &memory, 0, capture, &check).unwrap()
            else {
                panic!("source stopped before replay")
            };
            traversal.verified_document = true;
            traversal.claim_text_paths = Some(&paths);
            let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
                panic!("cursor stopped before replay")
            };
            assert_original_text_paths(&cursor);
            assert!(traversal.claim_texts_at(1).is_none());
            let other = bytes.to_vec();
            let ControlFlow::Continue(mut foreign) =
                SourceTraversal::new(&other, &memory, 0, None).unwrap()
            else {
                panic!("unexpected foreign source stop")
            };
            foreign.claim_text_paths = Some(&paths);
            assert!(foreign.claim_texts_at(0).is_none());

            let ControlFlow::Continue(mut escaped) =
                SourceTraversal::new_checked(bytes, &memory, 0, capture, &check).unwrap()
            else {
                panic!("escaped source stopped before replay")
            };
            escaped.verified_document = true;
            escaped.claim_text_paths = Some(&paths);
            let ControlFlow::Continue(escaped_cursor) = SourceCursor::new(&escaped, 0).unwrap()
            else {
                panic!("escaped cursor stopped before replay")
            };
            assert_escaped_delivery_stops(&escaped_cursor, &stop);
            assert_eq!(escaped.checkpoint_offset(), Some(author.value()));

            stop.set(true);
            assert!(
                cursor
                    .visit_verified_member_path(&["producer", "name"], &mut |_| panic!(
                        "delivered after checkpoint"
                    ))
                    .is_break()
            );
            assert_eq!(traversal.checkpoint_offset(), Some(name.value()));

            stop.set(false);
            let ControlFlow::Continue(mut nested) =
                SourceTraversal::new_checked(bytes, &memory, 0, capture, &check).unwrap()
            else {
                panic!("nested source stopped before replay")
            };
            nested.verified_document = true;
            nested.claim_text_paths = Some(&paths);
            let ControlFlow::Continue(nested_cursor) = SourceCursor::new(&nested, 0).unwrap()
            else {
                panic!("nested cursor stopped before replay")
            };
            assert_nested_delivery_stops(&nested_cursor, &stop);
            assert!(nested.checkpoint_offset().is_some());
            Ok::<_, Infallible>(())
        })
        .unwrap();
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn assert_original_text_paths(cursor: &SourceCursor<'_, '_, '_, '_, ResourceBounds>) {
        use precision_wire_model::{SourceObjectProvider, SourceValue, WireText};

        assert!(
            cursor
                .visit_verified_member_path(&["producer"], &mut |node| {
                    let SourceNode::Object(object) = node else {
                        panic!("producer object");
                    };
                    let version = object.verified_member_path(&["version"]).unwrap();
                    version.visit_source_root(&mut |leaf| {
                        assert!(matches!(leaf, SourceNode::Text(WireText::Characters(_))));
                        ControlFlow::Continue(())
                    })
                })
                .is_continue()
        );
        assert!(
            cursor
                .visit_verified_member_path(&["producer", "name"], &mut |leaf| {
                    assert!(matches!(leaf, SourceNode::Text(WireText::Utf8("tool"))));
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
        assert!(
            cursor
                .visit_verified_member_path(&["attribution", "author"], &mut |leaf| {
                    assert!(matches!(leaf, SourceNode::Text(WireText::Characters(_))));
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
        assert!(
            cursor
                .visit_verified_member_path(&["detail"], &mut |leaf| {
                    let SourceNode::Text(WireText::Characters(text)) = leaf else {
                        panic!("expected escaped detail");
                    };
                    let mut decoded = String::new();
                    assert!(
                        text.visit_characters(&mut |character| {
                            decoded.push(character);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                    );
                    assert_eq!(decoded, "a\tb");
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
        assert!(cursor.has_observed_text_path(&["value", "name"]));
        assert!(!cursor.has_observed_text_path(&["producer"]));
        assert!(
            cursor
                .visit_verified_member_path(&["value", "name"], &mut |leaf| {
                    assert!(matches!(leaf, SourceNode::Text(WireText::Utf8("symbol"))));
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
    }

    fn assert_nested_delivery_stops(
        nested_cursor: &SourceCursor<'_, '_, '_, '_, ResourceBounds>,
        stop: &std::cell::Cell<bool>,
    ) {
        use precision_wire_model::{SourceObjectProvider, SourceValue};

        assert!(
            nested_cursor
                .visit_verified_member_path(&["producer"], &mut |node| {
                    let SourceNode::Object(object) = node else {
                        panic!("producer object");
                    };
                    let version = object.verified_member_path(&["version"]).unwrap();
                    stop.set(true);
                    assert!(
                        version
                            .visit_source_root(&mut |_| panic!("nested delivery after checkpoint"))
                            .is_break()
                    );
                    ControlFlow::Continue(())
                })
                .is_break()
        );
    }

    fn assert_escaped_delivery_stops(
        escaped_cursor: &SourceCursor<'_, '_, '_, '_, ResourceBounds>,
        stop: &std::cell::Cell<bool>,
    ) {
        use precision_wire_model::{SourceObjectProvider, WireText};

        assert!(
            escaped_cursor
                .visit_verified_member_path(&["attribution", "author"], &mut |leaf| {
                    assert!(matches!(leaf, SourceNode::Text(WireText::Characters(_))));
                    stop.set(true);
                    ControlFlow::Continue(())
                })
                .is_break()
        );
    }

    fn observed_text_paths(
        bytes: &[u8],
    ) -> (
        crate::codec::source::ClaimTextPaths<'_>,
        precision_wire_model::SourcePosition,
        precision_wire_model::SourcePosition,
    ) {
        use crate::codec::source::ClaimTextPaths;
        use precision_wire_model::SourcePosition;
        let position = |literal: &[u8]| {
            SourcePosition::new(
                bytes
                    .windows(literal.len())
                    .position(|value| value == literal)
                    .unwrap(),
            )
        };
        let name = position(br#""tool""#);
        let producer = position(br#"{"name":"tool""#);
        let author = position(br#""\u0061lice""#);
        let paths = ClaimTextPaths::from_checked_fields(
            bytes,
            SourcePosition::new(0),
            Some([producer, name, position(br#""v1""#)]),
            [None, Some(author), None],
            Some(position(br#""symbol""#)),
            Some(position(br#""a\tb""#)),
        );
        (paths, name, author)
    }

    #[test]
    fn verified_member_paths_replay_decoded_leaves_from_the_original_document() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let document = SourceDocument::parse(
            br#"{"skip":[{"x":1}],"data":{"\u006dodel":"m\u00e9","empty":null}}"#,
            &memory,
        )
        .unwrap();
        let retained = memory.retained_bytes();
        let projected = document
            .project(&mut |context, root| {
                let SourceNode::Object(object) = root else {
                    panic!("root object");
                };
                assert!(object.can_replay_member_paths());
                for (parts, expected) in [
                    (["data", "model"], Some("mé")),
                    (["data", "absent"], None),
                    (["data", "empty"], None),
                    (["missing", "model"], None),
                ] {
                    let member = object.verified_member_path(&parts).unwrap();
                    assert_eq!(
                        try_project_local_source(context, &member, &mut |node| {
                            match (node, expected) {
                                (SourceNode::Text(text), Some(expected)) => {
                                    assert_eq!(
                                        text.try_equals_in(expected, context).unwrap(),
                                        ControlFlow::Continue(true)
                                    );
                                }
                                (SourceNode::Null, None) => {}
                                _ => panic!("unexpected member value for {parts:?}"),
                            }
                            ControlFlow::Continue(())
                        })
                        .unwrap(),
                        Some(Projection::Completed)
                    );
                }
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(memory.retained_bytes(), retained);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn verified_member_path_retains_the_original_checkpoint_before_delivery() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let stop = std::cell::Cell::new(false);
        let checkpoint = || {
            if stop.get() {
                Err(std::io::Error::other("original path checkpoint"))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) = SourceDocument::parse_checked(
            br#"{"object":{"selected":"value"}}"#,
            &memory,
            &checkpoint,
        )
        .unwrap() else {
            panic!("parse stopped");
        };
        let outcome = document.project(&mut |context, root| {
            let SourceNode::Object(object) = root else {
                panic!("root object");
            };
            let member = object
                .verified_member_path(&["object", "selected"])
                .unwrap();
            stop.set(true);
            let result = try_project_local_source(context, &member, &mut |_| {
                panic!("delivered after checkpoint")
            });
            assert!(
                matches!(result, Ok(Some(Projection::Stopped)) | Err(_)),
                "{result:?}"
            );
            ControlFlow::Break(())
        });
        assert!(
            matches!(outcome, Err(SourceError::Checkpoint { source, .. })
            if source.to_string() == "original path checkpoint")
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn private_unnamed_value_delivery_keeps_its_structural_cause_without_a_sink_call() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(traversal) =
            SourceTraversal::new(b"{}", &memory, 0, None).unwrap()
        else {
            panic!("unexpected source stop");
        };
        let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
            panic!("unexpected source stop");
        };
        let event = SourceEvent::builder()
            .span(11..15)
            .token(Token::Null)
            .member_name(false)
            .depth(1)
            .build();
        let mut effects = 0;
        assert!(
            cursor
                .deliver_member_event(&mut None, event.into(), &mut |_, _| {
                    effects += 1;
                    ControlFlow::Continue(())
                })
                .is_break()
        );
        assert_eq!(effects, 0);
        assert!(matches!(
            traversal.failure.borrow_mut().take(),
            Some(SourceError::Structure(
                SourceStructureError::MissingMemberName { offset: 11 }
            ))
        ));
        drop(cursor);
        drop(traversal);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
