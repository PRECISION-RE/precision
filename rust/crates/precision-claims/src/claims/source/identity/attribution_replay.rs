#![expect(
    clippy::similar_names,
    reason = "`content` names the claim content and `context` the source context"
)]

use std::ops::ControlFlow;

use precision_attribution::{AttributionField, DecisionOrigin, LlmPresenceKind, TrackingLevel};
use precision_wire_model::{
    ProjectionError, SourceContext, SourceNode, SourceObject, SourcePosition,
    checked_workspace_size, projection_checkpoint,
};

use crate::StoredAttributionIdentity;
use crate::claims::IdHasher;

use super::super::{error::ContentProjectionError, field::with_optional_field};
use super::attribution::{read_level_text, read_origin_text, read_stored_origin};
use super::member_replay::{replay_member, replay_text_member};
use super::plain_native::PlainProofError;
use super::stored_text::{StoredClaimIdentityText, StoredClaimTextLeaf};
use super::text::{consume_text_node, hash_attribution_literal, hash_text};
use super::{in_admitted_identity_scratch, with_identity_scratch};

#[derive(Clone, Copy)]
enum Participation {
    Absent,
    Named,
    Positional,
}

const LLM: &[&str] = &["attribution", "llm"];

/// Hashes a named attribution whose declaration has already been validated by the caller.
/// A positional representation declines this route before changing the hash.
pub(super) fn append_verified_attribution(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    checked: Option<StoredAttributionIdentity>,
) -> Result<ControlFlow<(), bool>, ContentProjectionError> {
    if let Some(metadata) = checked {
        return append_checked_attribution(
            context,
            hasher,
            metadata,
            false,
            0,
            |hasher, field, path| append_text(context, content, hasher, field, path),
        )
        .map(|flow| flow.map_continue(|()| true));
    }
    let bytes = const {
        checked_workspace_size(
            0,
            &[
                size_of::<TrackingLevel>(),
                size_of::<Participation>(),
                size_of::<std::slice::Iter<'_, AttributionField>>(),
                size_of::<AttributionField>(),
                size_of::<Option<DecisionOrigin>>(),
                size_of::<Result<ControlFlow<()>, ContentProjectionError>>(),
            ],
        )
    }?;
    with_identity_scratch(context, bytes, || {
        hash_verified_attribution(context, content, hasher)
    })
}

/// The tracking level the content declares, `None` when it declares none, read under a charge of its own.
fn read_level(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
) -> Result<ControlFlow<(), Option<TrackingLevel>>, ContentProjectionError> {
    let frame = context.reserve(
        1,
        size_of::<Result<ControlFlow<(), Option<TrackingLevel>>, ContentProjectionError>>() as u64,
    );
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame?;
    let ControlFlow::Continue(level) = replay_member(
        context,
        content,
        &["attribution", "level"],
        |node| match node {
            SourceNode::Text(text) => {
                read_level_text(context, text).map(|result| result.map_continue(Some))
            }
            _ => Ok(ControlFlow::Continue(None)),
        },
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(level) = level else {
        return Ok(ControlFlow::Continue(None));
    };
    drop(frame);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(level)))
}

/// Appends whether a model took part, and keeps the form its entry has for the members that follow.
fn append_llm_presence(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    field: AttributionField,
    participation: &mut Participation,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let frame = context.reserve(
        1,
        size_of::<Result<ControlFlow<(), Participation>, ContentProjectionError>>() as u64,
    );
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame?;
    let ControlFlow::Continue(shape) = replay_member(context, content, LLM, |node| {
        Ok(ControlFlow::Continue(match node {
            SourceNode::Null => Participation::Absent,
            SourceNode::Object(_) => Participation::Named,
            _ => Participation::Positional,
        }))
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    *participation = shape;
    drop(frame);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let present = !matches!(*participation, Participation::Absent);
    append_literal(
        context,
        hasher,
        field,
        LlmPresenceKind::from_participation(present).name(),
    )
}

fn hash_verified_attribution(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<(), bool>, ContentProjectionError> {
    let ControlFlow::Continue(level) = read_level(context, content)? else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(level) = level else {
        return Ok(ControlFlow::Continue(false));
    };
    let mut participation = Participation::Absent;
    hasher.text(level.name());
    for &field in level.retained_fields() {
        let outcome = match field {
            AttributionField::Client => {
                append_text(context, content, hasher, field, &["attribution", "client"])
            }
            AttributionField::Author => {
                append_text(context, content, hasher, field, &["attribution", "author"])
            }
            AttributionField::LlmPresence => {
                append_llm_presence(context, content, hasher, field, &mut participation)
            }
            AttributionField::Model => match participation {
                Participation::Named => append_text(
                    context,
                    content,
                    hasher,
                    field,
                    &["attribution", "llm", "model"],
                ),
                Participation::Positional => replay_member(context, content, LLM, |llm| {
                    with_optional_field(context, llm, "model", 0, |node| {
                        append_text_node(context, hasher, field, node)
                    })
                    .map(|flow| flow.map_continue(|_| ()))
                }),
                Participation::Absent => Ok(ControlFlow::Continue(())),
            },
            AttributionField::DecisionOrigin => {
                if level == TrackingLevel::Reduced {
                    append_origin(
                        context,
                        content,
                        hasher,
                        &["attribution", "decision_origin"],
                    )
                } else {
                    match participation {
                        Participation::Named => append_origin(
                            context,
                            content,
                            hasher,
                            &["attribution", "llm", "decision_origin"],
                        ),
                        Participation::Positional => {
                            append_typed_origin(context, content, hasher, LLM)
                        }
                        Participation::Absent => {
                            append_literal(context, hasher, field, DecisionOrigin::Human.name())
                        }
                    }
                }
            }
        }?;
        if outcome.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(true))
}

/// Shares the field order for attribution with verified metadata across source representations.
pub(super) fn append_checked_attribution(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    metadata: StoredAttributionIdentity,
    admitted: bool,
    pending_reply: usize,
    mut text: impl FnMut(
        &mut IdHasher,
        AttributionField,
        &[&str],
    ) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    // The append owns one admitted reply even while each checkpoint is
    // deciding its outcome. A checkpoint failure moves directly into it.
    const CHECKPOINT_REPLY: usize = size_of::<Result<ControlFlow<()>, ContentProjectionError>>();
    let append = || {
        if checked_metadata_checkpoint(context, CHECKPOINT_REPLY)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let level = metadata.level();
        hasher.text(level.name());
        for &field in level.retained_fields() {
            const {
                assert!(size_of::<CheckedAttributionValue>() <= CHECKPOINT_REPLY);
            }
            let outcome = match checked_attribution_value(metadata, field) {
                CheckedAttributionValue::Text(_, path) => text(hasher, field, path),
                CheckedAttributionValue::Literal(value) => append_checked_attribution_literal(
                    context,
                    hasher,
                    field,
                    value,
                    admitted,
                    CHECKPOINT_REPLY,
                ),
                CheckedAttributionValue::Absent => Ok(ControlFlow::Continue(())),
                CheckedAttributionValue::Invalid => {
                    Err(ContentProjectionError::UnreportedTypedFailure)
                }
            }?;
            if outcome.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    };
    if admitted {
        in_admitted_identity_scratch(append)
    } else {
        // The callback's result slot receives the loop's verdict after its last
        // field. The cursor needs no separate copy of the same typed result.
        super::super::with_content_scratch_in(
            context,
            checked_attribution_frame_bytes() as u64,
            pending_reply,
            append,
        )
    }
}

enum CheckedAttributionValue {
    Text(StoredClaimTextLeaf, &'static [&'static str]),
    Literal(&'static str),
    Absent,
    Invalid,
}

fn checked_attribution_value(
    metadata: StoredAttributionIdentity,
    field: AttributionField,
) -> CheckedAttributionValue {
    use CheckedAttributionValue::{Absent, Invalid, Literal, Text};
    let participating = matches!(metadata, StoredAttributionIdentity::Complete(Some(_)));
    match field {
        AttributionField::Client => Text(StoredClaimTextLeaf::Client, &["attribution", "client"]),
        AttributionField::Author => Text(StoredClaimTextLeaf::Author, &["attribution", "author"]),
        AttributionField::LlmPresence => {
            Literal(LlmPresenceKind::from_participation(participating).name())
        }
        AttributionField::Model if participating => {
            Text(StoredClaimTextLeaf::Model, &["attribution", "llm", "model"])
        }
        AttributionField::Model => Absent,
        AttributionField::DecisionOrigin => match metadata.decision_origin() {
            Some(origin) => Literal(origin.name()),
            None => Invalid,
        },
    }
}

fn append_checked_attribution_literal(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    field: AttributionField,
    value: &'static str,
    admitted: bool,
    reply: usize,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if checked_metadata_checkpoint(context, reply)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if admitted {
        return append_admitted_literal(hasher, field, value);
    }
    hash_attribution_literal(context, field, value, hasher, reply)
}

fn append_admitted_literal<Failure: From<ProjectionError>>(
    hasher: &mut IdHasher,
    field: AttributionField,
    value: &str,
) -> Result<ControlFlow<()>, Failure> {
    in_admitted_identity_scratch(|| {
        let Ok(ControlFlow::Continue(())) = hasher.attribution_entry_from(field, value);
        Ok(ControlFlow::Continue(()))
    })
}

/// Hashes checked plain attribution leaves without retaining a replay path or character visitor.
pub(super) fn append_plain_attribution(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    metadata: StoredAttributionIdentity,
    text: &dyn StoredClaimIdentityText<'_>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    const REPLY: usize = size_of::<Result<ControlFlow<()>, ContentProjectionError>>();
    append_plain_attribution_with(
        hasher,
        metadata,
        text,
        |at| super::super::native_sequence::native_checkpoint(context, at).map_err(Into::into),
        || checked_metadata_checkpoint(context, REPLY),
        || ContentProjectionError::UnreportedTypedFailure,
    )
}

pub(super) fn append_inert_plain_attribution(
    hasher: &mut IdHasher,
    metadata: StoredAttributionIdentity,
    text: &dyn StoredClaimIdentityText<'_>,
    check: &impl Fn(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
) -> Result<ControlFlow<()>, PlainProofError> {
    append_plain_attribution_with(
        hasher,
        metadata,
        text,
        |at| check(at).map_err(Into::into),
        || {
            if check(None)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            // The original local source checkpoint was proved inert before
            // entering this admitted hash. It has no provider callback.
            Ok(projection_checkpoint()?)
        },
        || PlainProofError::Unavailable,
    )
}

fn append_plain_attribution_with<Failure: From<ProjectionError>>(
    hasher: &mut IdHasher,
    metadata: StoredAttributionIdentity,
    text: &dyn StoredClaimIdentityText<'_>,
    check: impl Fn(Option<SourcePosition>) -> Result<ControlFlow<()>, Failure>,
    check_metadata: impl Fn() -> Result<ControlFlow<()>, Failure>,
    unavailable: impl Fn() -> Failure,
) -> Result<ControlFlow<()>, Failure> {
    in_admitted_identity_scratch(|| {
        if check_metadata()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let level = metadata.level();
        hasher.text(level.name());
        for &field in level.retained_fields() {
            let projected = match checked_attribution_value(metadata, field) {
                CheckedAttributionValue::Text(leaf, _) => {
                    if leaf == StoredClaimTextLeaf::Model && text.position(leaf).is_none() {
                        check(None)?
                    } else {
                        let (position, value) = text.leaf(leaf).ok_or_else(&unavailable)?;
                        if check(Some(position))?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let Ok(ControlFlow::Continue(())) =
                            hasher.attribution_entry_from(field, value);
                        check(Some(position))?
                    }
                }
                CheckedAttributionValue::Literal(value) => {
                    if check_metadata()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    append_admitted_literal(hasher, field, value)?
                }
                CheckedAttributionValue::Absent => ControlFlow::Continue(()),
                CheckedAttributionValue::Invalid => return Err(unavailable()),
            };
            if projected.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    })
}

pub(super) fn plain_attribution_workspace(text_scan: usize) -> usize {
    let selecting = size_of::<CheckedAttributionValue>();
    let reading = text_scan
        + size_of::<(
            StoredClaimTextLeaf,
            Option<(precision_wire_model::SourcePosition, &str)>,
        )>();
    let checking = size_of::<(
        &str,
        precision_wire_model::SourcePosition,
        Result<ControlFlow<()>, ProjectionError>,
    )>();
    let writing = size_of::<(&str, Result<ControlFlow<()>, PlainProofError>)>();
    checked_attribution_frame_bytes()
        + size_of::<(&mut IdHasher, &dyn StoredClaimIdentityText<'_>, &(), &())>()
        + selecting.max(reading).max(checking).max(writing)
}

const fn checked_attribution_frame_bytes() -> usize {
    size_of::<TrackingLevel>()
        + size_of::<std::slice::Iter<'_, AttributionField>>()
        + size_of::<AttributionField>()
        + size_of::<StoredAttributionIdentity>()
}

pub(super) const fn proved_attribution_workspace(text_scan: usize) -> usize {
    checked_attribution_frame_bytes()
        + text_scan
        + size_of::<(&SourceContext<'_>, &mut IdHasher, AttributionField, &[&str])>()
        + 2 * size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
}

fn checked_metadata_checkpoint(
    context: &SourceContext<'_>,
    admitted_reply: usize,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(checked) = context.local_source_checkpoint()? {
        return Ok(checked);
    }
    let bytes = checked_workspace_size(
        0,
        &[
            context.local_scratch_guard_bytes(),
            size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
                .saturating_sub(admitted_reply),
            size_of::<&SourceContext<'_>>(),
        ],
    )?;
    // This checkpoint ends here. It needs an original local admission, but
    // no independently owned receipt that could outlive the callback.
    context.with_local_scratch(
        bytes,
        || Ok(()),
        |source| match source {
            precision_wire_model::ProjectionError::Scratch(source) => {
                ContentProjectionError::Scratch(source)
            }
            source => ContentProjectionError::Projection(source),
        },
    )
}

fn append_text(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    field: AttributionField,
    path: &[&str],
) -> Result<ControlFlow<()>, ContentProjectionError> {
    replay_text_member(context, content, path, |node| {
        if field == AttributionField::Model && matches!(node, SourceNode::Null) {
            return Ok(ControlFlow::Continue(()));
        }
        append_text_node(context, hasher, field, node)
    })
}

fn append_text_node(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    field: AttributionField,
    node: SourceNode<'_>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    consume_text_node(node, &mut |text| {
        hash_text(context, field.name(), text, |text| {
            hasher.attribution_entry_from(field, text)
        })
    })
}

fn append_literal(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    field: AttributionField,
    value: &'static str,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    hash_attribution_literal(context, field, value, hasher, 0)
}

fn append_origin(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    path: &[&str],
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let ControlFlow::Continue(origin) = replay_member(context, content, path, |node| match node {
        SourceNode::Text(text) => read_origin_text(context, text),
        _ => Ok(ControlFlow::Continue(None)),
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some(origin) = origin else {
        // The declared enum also accepts a unit variant with an explicit null payload.
        let parent = path.split_last().map_or(path, |(_, parent)| parent);
        return append_typed_origin(context, content, hasher, parent);
    };
    append_literal(
        context,
        hasher,
        AttributionField::DecisionOrigin,
        origin.name(),
    )
}

fn append_typed_origin(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    path: &[&str],
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let ControlFlow::Continue(origin) = replay_member(context, content, path, |parent| {
        read_stored_origin(context, parent)
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    append_literal(
        context,
        hasher,
        AttributionField::DecisionOrigin,
        origin.name(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt, TypedFailureCapture,
    };
    use std::cell::Cell;

    #[derive(Debug)]
    struct StopOnRelease<'scope> {
        capture: &'scope TypedFailureCapture,
        armed: Cell<bool>,
    }

    impl ScratchAccount for StopOnRelease<'_> {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            if self.armed.replace(false) {
                assert_eq!(self.capture.capture(), Ok(true));
            }
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    use super::super::stored_text::StoredTextReplayFailure;
    use precision_wire_model::{SourcePosition, WireText};
    use std::cell::RefCell;

    struct Leaves;
    impl StoredClaimIdentityText<'static> for Leaves {
        fn leaf(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, &'static str)> {
            let (offset, text) = match field {
                StoredClaimTextLeaf::Client => (10, "client-fixture"),
                StoredClaimTextLeaf::Author => (20, "author-fixture"),
                StoredClaimTextLeaf::Model => (30, "model-fixture"),
                _ => return None,
            };
            Some((SourcePosition::new(offset), text))
        }

        fn position(&self, field: StoredClaimTextLeaf) -> Option<SourcePosition> {
            self.leaf(field).map(|(position, _)| position)
        }

        fn visit_leaf(
            &self,
            _: &SourceContext<'_>,
            _: StoredClaimTextLeaf,
            _: u64,
            _: &mut dyn FnMut(WireText<'_>) -> Result<ControlFlow<()>, StoredTextReplayFailure>,
        ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure> {
            panic!("plain leaf hashing requested character replay")
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Check {
        Callback(Option<usize>),
        Local,
    }

    #[derive(Debug)]
    struct Account {
        calls: RefCell<Vec<Check>>,
        stop: Option<usize>,
    }

    impl Account {
        fn record(&self, check: Check) -> ControlFlow<()> {
            let mut calls = self.calls.borrow_mut();
            calls.push(check);
            if self.stop == Some(calls.len()) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }

    impl ScratchAccount for Account {
        fn checkpoint(&self) -> ControlFlow<()> {
            self.record(Check::Callback(None))
        }

        fn checkpoint_at(&self, position: SourcePosition) -> ControlFlow<()> {
            self.record(Check::Callback(Some(position.value())))
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(self.record(Check::Local))
        }
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            Err(ScratchRefusal)
        }
        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("no scratch was admitted")
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Err(ScratchRefusal)
        }
    }

    #[test]
    fn plain_attribution_has_the_same_hash_and_original_checkpoint_order() {
        for metadata in [
            StoredAttributionIdentity::Minimal,
            StoredAttributionIdentity::Reduced(DecisionOrigin::Llm),
            StoredAttributionIdentity::Complete(None),
            StoredAttributionIdentity::Complete(Some(DecisionOrigin::Human)),
        ] {
            let run = |plain: bool, stop| {
                let account = Account {
                    calls: RefCell::new(Vec::new()),
                    stop,
                };
                let context = SourceContext::charged(&account);
                let mut hasher = IdHasher::new("plain-attribution-fixture");
                let projected = if plain {
                    append_plain_attribution(&context, &mut hasher, metadata, &Leaves)
                } else {
                    append_checked_attribution(
                        &context,
                        &mut hasher,
                        metadata,
                        true,
                        0,
                        |hasher, field, _| {
                            let leaf = match field {
                                AttributionField::Client => StoredClaimTextLeaf::Client,
                                AttributionField::Author => StoredClaimTextLeaf::Author,
                                AttributionField::Model => StoredClaimTextLeaf::Model,
                                _ => panic!("unexpected attribution leaf"),
                            };
                            let (position, text) = Leaves.leaf(leaf).unwrap();
                            if context.checkpoint_at(position)?.is_break() {
                                return Ok(ControlFlow::Break(()));
                            }
                            hasher.attribution_entry_from(field, text).unwrap();
                            Ok(context.checkpoint_at(position)?)
                        },
                    )
                }
                .unwrap();
                (projected, hasher.finish(), account.calls.into_inner())
            };
            let original = run(false, None);
            assert_eq!(run(true, None), original);
            for stop in 1..=original.2.len() {
                assert_eq!(run(true, Some(stop)), run(false, Some(stop)));
            }
        }
    }

    #[test]
    fn retained_attribution_stops_before_hashing_when_effect_release_refuses() {
        let reply = size_of::<Result<ControlFlow<()>, ContentProjectionError>>();
        for admitted_reply in [0, reply] {
            let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                let account = StopOnRelease {
                    capture,
                    armed: Cell::new(false),
                };
                let context = SourceContext::charged(&account);
                let _reply = (admitted_reply != 0)
                    .then(|| context.reserve(1, admitted_reply as u64).unwrap());
                account.armed.set(true);
                assert!(
                    checked_metadata_checkpoint(&context, admitted_reply)
                        .unwrap()
                        .is_break()
                );
                assert!(!account.armed.get());
                Err::<(), _>(std::io::Error::other("original release refusal"))
            });
            assert!(matches!(outcome,
                Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.to_string() == "original release refusal"
            ));
        }
    }
}
