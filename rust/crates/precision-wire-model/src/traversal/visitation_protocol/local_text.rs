use std::{error::Error, ops::ControlFlow};

use super::state::VisitationState;
use crate::traversal::root_scope::{RootScope, record_fault};
use crate::{
    Projection, ProjectionError, ProjectionVisitError, SourceContext, TypedFailureCapture, WireText,
};

/// Holds the concrete text receiver in one frame. Accounts without a reusable checkpoint
/// continue to admit each character's delivery through the ordinary checked protocol.
pub(crate) fn visit_charged_text<Domain: Error + 'static, Consumer>(
    context: &SourceContext<'_>,
    text: WireText<'_>,
    consumer: &mut Consumer,
) -> Result<Projection, ProjectionVisitError<Domain>>
where
    Consumer: FnMut(char) -> Result<ControlFlow<()>, Domain>,
{
    let projection = |source| ProjectionVisitError::Projection { source };
    match context.local_source_checkpoint().map_err(projection)? {
        Some(ControlFlow::Continue(())) => {
            visit_text_in_frame::<true, _, _>(context, text, consumer)
        }
        Some(ControlFlow::Break(())) => Ok(Projection::Stopped),
        None => visit_text_in_frame::<false, _, _>(context, text, consumer),
    }
}

/// Bytes live while the characters of a text are delivered, `source` being the bytes of the text's own reader.
fn text_delivery_frame_bytes<const LOCAL: bool, Domain: Error + 'static, Consumer>(
    source: usize,
) -> Result<u64, ProjectionError> {
    crate::checked_workspace_size(
        source as u64,
        &[
            VisitationState::<Domain>::text_delivery_bytes(),
            size_of::<(
                &SourceContext<'_>,
                &VisitationState<'_, Domain>,
                &mut Consumer,
            )>(),
            size_of::<(&mut Consumer, char)>(),
            if LOCAL {
                0
            } else {
                size_of::<(&SourceContext<'_>, bool)>()
            },
        ],
    )
}

pub(crate) fn visit_text_in_frame<const LOCAL: bool, Domain: Error + 'static, Consumer>(
    context: &SourceContext<'_>,
    text: WireText<'_>,
    consumer: &mut Consumer,
) -> Result<Projection, ProjectionVisitError<Domain>>
where
    Consumer: FnMut(char) -> Result<ControlFlow<()>, Domain>,
{
    let projection = |source| ProjectionVisitError::Projection { source };
    let _scope = RootScope::enter();
    let reply = VisitationState::<Domain>::text_reply_bytes();
    let source = match text {
        WireText::Utf8(_) => size_of::<std::str::Chars<'_>>(),
        WireText::Characters(_) => {
            size_of::<&dyn crate::WireCharacters>() + size_of::<&mut crate::CharacterVisitor<'_>>()
        }
    };
    let nested = !LOCAL && context.supports_nested_local_scratch();
    let prepare = size_of::<(
        &SourceContext<'_>,
        WireText<'_>,
        &mut Consumer,
        &mut Option<TypedFailureCapture>,
        bool,
    )>();
    let delivery = text_delivery_frame_bytes::<LOCAL, Domain, Consumer>(source)
        .map_err(|source| projection(record_fault(source)))?;
    let resident = crate::checked_workspace_size(
        0,
        &[
            size_of::<RootScope>(),
            context.local_scratch_guard_bytes(),
            size_of::<bool>(),
        ],
    )
    .map_err(|source| projection(record_fault(source)))?;
    // The provider prepares its continuation before constructing the
    // delivery state. Both pending results carry only an empty tag then.
    let preparing =
        crate::checked_workspace_size(resident, &[prepare, size_of::<[Option<()>; 2]>()])
            .map_err(|source| projection(record_fault(source)))?;
    let reply_moves = LOCAL || nested;
    let active = if reply_moves {
        let giving = crate::checked_workspace_size(delivery, &[size_of::<Option<()>>()])
            .map_err(|source| projection(record_fault(source)))?;
        // The text and its visitor have retired before the state returns its
        // reply. Keep the full state while that reply is selected.
        let finishing = crate::checked_workspace_size(
            reply as u64,
            &[
                size_of::<VisitationState<'_, Domain>>(),
                size_of::<ControlFlow<()>>(),
            ],
        )
        .map_err(|source| projection(record_fault(source)))?;
        giving.max(finishing)
    } else {
        crate::checked_workspace_size(delivery, &[reply])
            .map_err(|source| projection(record_fault(source)))?
    };
    let visiting = crate::checked_workspace_size(
        resident
            .checked_add(active)
            .ok_or_else(|| projection(record_fault(ProjectionError::WorkspaceSizeOverflow)))?,
        &[size_of::<Option<TypedFailureCapture>>()],
    )
    .map_err(|source| projection(record_fault(source)))?;
    let mut capture = None;
    let capture = &mut capture;
    let visit = move || {
        let capture = capture.insert(TypedFailureCapture::new());
        let state = VisitationState::with_capture(capture);
        let visit = &state;
        let mut deliver = move |character| {
            let consume = || consumer(character);
            if LOCAL {
                visit.deliver_local(context, consume)
            } else {
                visit.deliver_prepared_text_callback(context, consume, nested)
            }
        };
        let produced = match text {
            WireText::Utf8(text) => text.chars().try_for_each(&mut deliver),
            WireText::Characters(text) => text.visit_characters(&mut deliver),
        };
        state.finish(produced)
    };
    let after_admission = visiting.saturating_sub(preparing);
    let visited = if reply_moves {
        context.with_local_text_scratch_phases(preparing, after_admission, visit, projection)?
    } else {
        context.with_local_scratch_phases(preparing, after_admission, visit, projection)?
    };
    Ok(match visited {
        ControlFlow::Break(()) => Projection::Stopped,
        ControlFlow::Continue(outcome) => outcome,
    })
}

/// Checks each Unicode scalar of borrowed text without retaining a consumer.
pub(crate) fn check_borrowed_text(
    context: &SourceContext<'_>,
    text: &str,
) -> Result<Projection, ProjectionError> {
    use crate::traversal::root_scope::pending_fault;
    use crate::traversal::typed_failure_scope::pending_typed_failure;

    let local = match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => true,
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => false,
    };
    let _scope = RootScope::enter();
    let check = || {
        let produced = text.chars().try_for_each(|_| {
            if !super::state::may_visit(false) {
                return ControlFlow::Break(());
            }
            if local {
                return match context.require_local_source_checkpoint() {
                    Ok(flow) => flow,
                    Err(source) => {
                        record_fault(source);
                        ControlFlow::Break(())
                    }
                };
            }
            // The frame owns the receipt. An original account without a
            // synchronous checkpoint still receives one admission per scalar.
            let Ok(_receipt) = context.reserve_scoped(1, 0) else {
                record_fault(crate::ScratchRefusal.into());
                return ControlFlow::Break(());
            };
            if super::state::may_visit(false) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        });
        if let Some(source) = pending_fault() {
            return Err(source);
        }
        if pending_typed_failure() {
            return Ok(Projection::Stopped);
        }
        Ok(produced.into())
    };
    let receiving = size_of::<Result<ControlFlow<()>, ProjectionError>>().max(if local {
        0
    } else {
        size_of::<Result<crate::ScopedSourceScratchReceipt<'_>, crate::ScratchRefusal>>().max(
            size_of::<crate::ScopedSourceScratchReceipt<'_>>()
                + size_of::<Option<ProjectionError>>(),
        )
    });
    let scanning = crate::checked_workspace_size(
        receiving as u64,
        &[
            size_of::<std::str::Chars<'_>>(),
            size_of::<(&SourceContext<'_>, bool)>(),
        ],
    )
    .map_err(record_fault)?;
    let bytes = crate::checked_workspace_size(
        scanning.max(size_of_val(&check) as u64),
        &[
            VisitationState::<std::convert::Infallible>::text_reply_bytes(),
            context.local_scratch_guard_bytes(),
        ],
    )
    .map_err(record_fault)?;
    Ok(context
        .with_local_scratch(bytes, check, record_fault)?
        .continue_value()
        .unwrap_or(Projection::Stopped))
}

/// Compares text after the account supplied its synchronous checkpoint.
/// Comparison has no fallible consumer, so its stop belongs to one local state.
pub(crate) fn compare_local_text(
    context: &SourceContext<'_>,
    text: WireText<'_>,
    expected: &str,
    admitted: bool,
) -> Result<ControlFlow<(), bool>, ProjectionError> {
    let _scope = RootScope::enter();
    let compare = move || {
        let mut comparison = LocalTextComparison {
            context,
            expected: expected.chars(),
            state: ComparisonState::Reading,
        };
        let produced = text.visit_characters(&mut |character| comparison.observe(character));
        comparison.finish(produced)
    };
    if admitted {
        return compare();
    }
    let decoder = match text {
        WireText::Utf8(_) => size_of::<std::str::Chars<'_>>(),
        WireText::Characters(_) => character_decoder_bytes(),
    };
    let decoding = comparison_decoder_workspace(decoder)?;
    compare_text_in_frame(context, decoding, compare)
}

const fn character_decoder_bytes() -> usize {
    size_of::<&dyn crate::WireCharacters>() + size_of::<&mut crate::CharacterVisitor<'_>>()
}

fn comparison_decoder_workspace(decoder: usize) -> Result<u64, ProjectionError> {
    crate::checked_workspace_size(
        decoder as u64,
        &[
            size_of::<LocalTextComparison<'_, '_, '_>>(),
            size_of::<&mut LocalTextComparison<'_, '_, '_>>(),
            size_of::<(char, Option<char>)>(),
        ],
    )
    .map_err(record_fault)
}

/// Workspace for original character delivery inside the selector's pending reply.
pub(crate) fn character_comparison_workspace() -> Result<u64, ProjectionError> {
    let decoder = comparison_decoder_workspace(character_decoder_bytes())?;
    let preparation = size_of::<(&SourceContext<'_>, WireText<'_>, &str)>() as u64;
    crate::checked_workspace_size(
        decoder.max(preparation),
        &[size_of::<RootScope>(), comparison_reply_bytes()],
    )
    .map_err(record_fault)
}

/// Maximum borrowed UTF-8 extent that can be counted by a single-byte cursor.
pub(crate) const MAX_COMPACT_PLAIN_COMPARISON_BYTES: usize = u8::MAX as usize;

/// Workspace for checking the borrowed text and replaying the original checkpoints.
pub(crate) fn plain_comparison_workspace() -> u64 {
    let checkpoint = size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>();
    let scanning = size_of::<(&[u8], &[u8], u8, u8)>() + size_of::<Option<&u8>>() + size_of::<u8>();
    let checking = size_of::<(u8, bool)>()
        + checkpoint.max(size_of::<Result<ControlFlow<(), bool>, ProjectionError>>());
    (size_of::<(&SourceContext<'_>, RootScope)>() + scanning.max(checking)) as u64
}

fn plain_comparison_steps(text: &[u8], expected: &[u8]) -> (u8, bool) {
    debug_assert_eq!(text.len(), expected.len());
    debug_assert!(text.len() <= MAX_COMPACT_PLAIN_COMPARISON_BYTES);
    let mut index = 0_u8;
    let mut checkpoints = 0_u8;
    while let Some(&byte) = text.get(usize::from(index)) {
        // Both inputs are valid UTF-8. A differing byte belongs to the
        // first differing scalar, whose checkpoint has to be replayed too.
        checkpoints += u8::from(byte & 0xc0 != 0x80);
        if expected.get(usize::from(index)) != Some(&byte) {
            return (checkpoints, false);
        }
        index += 1;
    }
    (checkpoints, true)
}

/// Compares borrowed UTF-8 under a caller-admitted local frame.
///
/// The standard iterator cannot emit a character after requesting a stop.
pub(crate) fn compare_admitted_utf8(
    context: &SourceContext<'_>,
    text: &str,
    expected: &str,
) -> Result<ControlFlow<(), bool>, ProjectionError> {
    let _scope = RootScope::enter();
    // Borrowed UTF-8 cannot execute a producer callback. The scanner drops
    // both text cursors before the provider's typed checkpoint result exists.
    let (mut checkpoints, equal) = plain_comparison_steps(text.as_bytes(), expected.as_bytes());
    while checkpoints != 0 {
        if context
            .require_local_source_checkpoint()
            .map_err(record_fault)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoints -= 1;
    }
    crate::projection_checkpoint().map(|flow| flow.map_continue(|()| equal))
}

fn compare_text_in_frame(
    context: &SourceContext<'_>,
    decoder: u64,
    operation: impl FnOnce() -> Result<ControlFlow<(), bool>, ProjectionError>,
) -> Result<ControlFlow<(), bool>, ProjectionError> {
    // The one-shot operation is consumed before the decoder receives the
    // comparison state. Only the original text and one callback borrow it.
    let bytes = crate::checked_workspace_size(
        decoder.max(size_of_val(&operation) as u64),
        &[
            comparison_reply_bytes(),
            context.local_scratch_guard_bytes(),
        ],
    )
    .map_err(record_fault)?;
    Ok(
        match context.with_local_scratch(bytes, operation, record_fault)? {
            ControlFlow::Continue(result) => result,
            ControlFlow::Break(()) => ControlFlow::Break(()),
        },
    )
}

fn comparison_reply_bytes() -> usize {
    type Outcome = Result<ControlFlow<(), bool>, ProjectionError>;
    // A decoder checkpoint, the producer verdict, and the enclosing scratch
    // outcome occupy the typed result in order. The successful comparison
    // remains live across the account's final checkpoint after the decoder.
    let checkpoint_result = size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let decoding = checkpoint_result + size_of::<ControlFlow<()>>();
    let provider = size_of::<Result<Projection, ProjectionError>>() + size_of::<ControlFlow<()>>();
    let cleanup = checkpoint_result + size_of::<Option<ControlFlow<(), bool>>>();
    decoding
        .max(provider)
        .max(cleanup)
        .max(size_of::<Option<Outcome>>())
        .max(size_of::<
            Result<ControlFlow<(), ControlFlow<(), bool>>, ProjectionError>,
        >())
}

#[derive(PartialEq, Eq)]
enum ComparisonState {
    Reading,
    Different,
    Stopped,
}

struct LocalTextComparison<'call, 'account, 'text> {
    context: &'call SourceContext<'account>,
    expected: std::str::Chars<'text>,
    state: ComparisonState,
}

impl LocalTextComparison<'_, '_, '_> {
    fn observe(&mut self, character: char) -> ControlFlow<()> {
        if !super::state::may_visit(self.state != ComparisonState::Reading) {
            return ControlFlow::Break(());
        }
        self.state = match self.context.require_local_source_checkpoint() {
            Ok(ControlFlow::Continue(())) if self.expected.next() == Some(character) => {
                return ControlFlow::Continue(());
            }
            Ok(ControlFlow::Continue(())) => ComparisonState::Different,
            Ok(ControlFlow::Break(())) => ComparisonState::Stopped,
            Err(source) => {
                record_fault(source);
                ComparisonState::Stopped
            }
        };
        ControlFlow::Break(())
    }

    fn finish(
        mut self,
        produced: ControlFlow<()>,
    ) -> Result<ControlFlow<(), bool>, ProjectionError> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let verdict =
            super::state::visit_outcome(produced, self.state != ComparisonState::Reading)?;
        if self.state == ComparisonState::Different {
            Ok(ControlFlow::Continue(false))
        } else if verdict == Projection::Stopped {
            Ok(ControlFlow::Break(()))
        } else {
            Ok(ControlFlow::Continue(self.expected.next().is_none()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible, ops::ControlFlow};

    use crate::{
        ProjectionError, ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext,
        SourceScratchReceipt, TypedFailureBoundaryError, WireText,
    };

    #[derive(Debug, Default)]
    struct LocalAccount {
        checkpoints: Cell<usize>,
        held: Cell<bool>,
        offered: Cell<u64>,
    }

    impl ScratchAccount for LocalAccount {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            panic!("a locally governed visitation must hold one scoped frame")
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("no raw receipt was issued")
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            panic!("each character reuses the same fixed frame")
        }

        fn local_source_checkpoint(&self) -> Option<std::ops::ControlFlow<()>> {
            let checks = self.checkpoints.get();
            self.checkpoints.set(checks + 1);
            Some(if checks < 2 {
                std::ops::ControlFlow::Continue(())
            } else {
                std::ops::ControlFlow::Break(())
            })
        }

        fn local_scratch_guard_bytes(&self) -> usize {
            0
        }

        fn with_local_scratch(
            &self,
            bytes: u64,
            resume: &mut dyn FnMut(),
        ) -> Result<(), ScratchRefusal> {
            self.offered.set(bytes);
            assert!(!self.held.replace(true));
            resume();
            assert!(self.held.replace(false));
            Ok(())
        }
    }

    #[test]
    fn local_source_checkpoint_prevents_the_next_character_effect() {
        let account = LocalAccount::default();
        let context = crate::SourceContext::charged(&account);
        let mut delivered = None;
        let outcome =
            crate::try_visit_text_in(&context, crate::WireText::Utf8("ab"), &mut |character| {
                assert!(account.held.get());
                assert!(delivered.replace(character).is_none());
                Ok::<_, Infallible>(std::ops::ControlFlow::Continue(()))
            })
            .unwrap();
        assert_eq!(outcome, crate::Projection::Stopped);
        assert_eq!(delivered, Some('a'));
        assert_eq!(account.checkpoints.get(), 3);
        assert!(!account.held.get());
    }

    #[test]
    fn borrowed_text_keeps_unicode_scalar_checkpoints_and_typed_raw_stops() {
        use crate::source::test_support::StoppingScratchAccount;
        use std::io;

        let account = LocalAccount::default();
        let context = SourceContext::charged(&account);
        assert_eq!(
            context.check_borrowed_text("é中").unwrap(),
            crate::Projection::Stopped
        );
        assert_eq!(account.checkpoints.get(), 3);
        assert!(!account.held.get());

        for refuse in [false, true] {
            let result = crate::with_typed_failure_scope(|capture| {
                let account = StoppingScratchAccount::new(capture, refuse);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 3).unwrap();
                account.arm_after(1);
                assert_eq!(
                    context.check_borrowed_text("é中").unwrap(),
                    crate::Projection::Stopped
                );
                assert_eq!(account.retained(), 3);
                drop(sibling);
                assert_eq!(account.retained(), 0);
                Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(result, Err(TypedFailureBoundaryError::Operation(source))
                if source.kind() == io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn equality_keeps_the_local_checkpoint_and_retires_the_frame() {
        for (received, expected, outcome, checks) in [
            ("é", "é", ControlFlow::Continue(true), 2),
            ("ab", "xb", ControlFlow::Continue(false), 2),
            ("ab", "ab", ControlFlow::Break(()), 3),
        ] {
            let account = LocalAccount::default();
            let context = crate::SourceContext::charged(&account);
            assert_eq!(
                WireText::Utf8(received)
                    .try_equals_in(expected, &context)
                    .unwrap(),
                outcome
            );
            assert_eq!(account.checkpoints.get(), checks);
            assert!(!account.held.get());
        }
    }

    #[test]
    fn admitted_utf8_keeps_source_checks_inside_the_original_frame() {
        for (received, expected, outcome, checks) in [
            ("é", "é", ControlFlow::Continue(true), 2),
            ("ab", "xb", ControlFlow::Continue(false), 2),
            ("ab", "ab", ControlFlow::Break(()), 3),
            ("a", "ab", ControlFlow::Continue(false), 0),
        ] {
            let account = LocalAccount::default();
            let context = SourceContext::charged(&account);
            let workspace = super::plain_comparison_workspace();
            let compared = context
                .with_local_scratch(
                    workspace,
                    || {
                        assert!(account.held.get());
                        WireText::Utf8(received).compare_in_context(expected, Some(&context), true)
                    },
                    std::convert::identity,
                )
                .unwrap();
            assert_eq!(compared, ControlFlow::Continue(outcome));
            assert_eq!(account.checkpoints.get(), checks);
            assert_eq!(account.offered.get(), workspace);
            assert!(!account.held.get());
        }
    }

    #[test]
    fn equality_rejects_a_decoded_source_continuing_after_the_mismatch() {
        #[derive(Debug)]
        struct IgnoresStop;
        impl crate::WireCharacters for IgnoresStop {
            fn utf8_len(&self) -> usize {
                2
            }

            fn visit_characters(
                &self,
                consume: &mut crate::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                assert!(consume('a').is_break());
                assert!(consume('b').is_break());
                ControlFlow::Continue(())
            }
        }

        let account = LocalAccount::default();
        let context = crate::SourceContext::charged(&account);
        let compared = WireText::Characters(&IgnoresStop).try_equals_in("xb", &context);
        assert!(matches!(compared, Err(ProjectionError::ContinueAfterStop)));
        assert_eq!(account.checkpoints.get(), 2);
        assert!(!account.held.get());
    }

    use crate::source::test_support::LimitedScratchAccount;

    #[derive(Debug)]
    struct DefaultLocalAccount {
        inner: LimitedScratchAccount,
        offered: Cell<u64>,
    }

    impl ScratchAccount for DefaultLocalAccount {
        fn reserve(&self, count: u64, bytes: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            assert_eq!(count, 1);
            self.offered.set(bytes);
            self.inner.reserve(count, bytes)
        }

        fn release(&self, token: ReleaseToken, count: u64, bytes: u64) {
            self.inner.release(token, count, bytes);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.inner.admit_entries(count)
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }
    }

    #[test]
    fn equality_and_visitation_keep_the_original_provider_guard() {
        let ample = DefaultLocalAccount {
            inner: LimitedScratchAccount::new(u64::MAX),
            offered: Cell::new(0),
        };
        let text = WireText::Utf8("a");
        assert_eq!(
            text.try_equals_in("a", &SourceContext::charged(&ample))
                .unwrap(),
            ControlFlow::Continue(true)
        );
        assert_eq!(ample.inner.retained(), 0);
        let offered = ample.offered.get();
        assert_eq!(
            ample.local_scratch_guard_bytes(),
            size_of::<crate::ScratchGrant<'_, DefaultLocalAccount>>()
        );
        let custom_frame = LocalAccount::default();
        assert_eq!(
            text.try_equals_in("a", &SourceContext::charged(&custom_frame))
                .unwrap(),
            ControlFlow::Continue(true),
        );
        assert_eq!(
            offered - custom_frame.offered.get(),
            ample.local_scratch_guard_bytes() as u64
        );

        let exact = DefaultLocalAccount {
            inner: LimitedScratchAccount::new(offered),
            offered: Cell::new(0),
        };
        assert_eq!(
            text.try_equals_in("a", &SourceContext::charged(&exact))
                .unwrap(),
            ControlFlow::Continue(true)
        );
        assert_eq!(exact.inner.retained(), 0);

        let short = DefaultLocalAccount {
            inner: LimitedScratchAccount::new(offered - 1),
            offered: Cell::new(0),
        };
        assert!(matches!(
            text.try_equals_in("a", &SourceContext::charged(&short)),
            Err(ProjectionError::Scratch(_))
        ));
        assert_eq!(short.inner.retained(), 0);

        let visit = |context: &SourceContext<'_>| {
            crate::try_visit_text_in(context, text, &mut |_| {
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            })
        };
        assert!(matches!(
            visit(&SourceContext::charged(&ample)),
            Ok(crate::Projection::Completed)
        ));
        let offered = ample.offered.get();
        let custom_frame = LocalAccount::default();
        assert!(matches!(
            visit(&SourceContext::charged(&custom_frame)),
            Ok(crate::Projection::Completed)
        ));
        assert_eq!(
            offered - custom_frame.offered.get(),
            ample.local_scratch_guard_bytes() as u64
        );
        assert_eq!(ample.inner.retained(), 0);
        assert!(!custom_frame.held.get());

        let exact = DefaultLocalAccount {
            inner: LimitedScratchAccount::new(offered),
            offered: Cell::new(0),
        };
        let short = DefaultLocalAccount {
            inner: LimitedScratchAccount::new(offered - 1),
            offered: Cell::new(0),
        };
        assert!(matches!(
            visit(&SourceContext::charged(&exact)),
            Ok(crate::Projection::Completed)
        ));
        assert!(matches!(
            visit(&SourceContext::charged(&short)),
            Err(crate::ProjectionVisitError::Projection {
                source: ProjectionError::Scratch(_),
            })
        ));
        assert_eq!(exact.inner.retained(), 0);
        assert_eq!(short.inner.retained(), 0);
    }

    #[test]
    fn charged_text_preserves_the_first_failure_at_frame_release() {
        use std::{io, ops::ControlFlow};

        #[derive(Debug)]
        struct ReleaseAccount<'capture> {
            capture: &'capture crate::TypedFailureCapture,
            local: bool,
            held: Cell<bool>,
            character_admissions: Cell<usize>,
            release: Cell<Option<Result<bool, crate::ProjectionError>>>,
        }

        impl ScratchAccount for ReleaseAccount<'_> {
            fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
                assert!(!self.local && self.held.get());
                self.character_admissions
                    .set(self.character_admissions.get() + 1);
                Ok(SourceScratchReceipt::raw())
            }

            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                assert!(self.held.get());
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                panic!("text does not admit collection entries")
            }

            fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
                self.local.then_some(ControlFlow::Continue(()))
            }

            fn with_local_scratch(
                &self,
                _: u64,
                resume: &mut dyn FnMut(),
            ) -> Result<(), ScratchRefusal> {
                assert!(!self.held.replace(true));
                resume();
                assert!(self.held.replace(false));
                self.release.set(Some(self.capture.capture()));
                Ok(())
            }
        }

        for (local, refuse) in [(false, false), (false, true), (true, false), (true, true)] {
            let result = crate::with_typed_failure_scope(|capture| {
                let account = ReleaseAccount {
                    capture,
                    local,
                    held: Cell::new(false),
                    character_admissions: Cell::new(0),
                    release: Cell::new(None),
                };
                let context = crate::SourceContext::charged(&account);
                let visited =
                    crate::try_visit_text_in(&context, crate::WireText::Utf8("a"), &mut |_| {
                        assert!(account.held.get());
                        if refuse {
                            Err(io::Error::from(io::ErrorKind::InvalidData))
                        } else {
                            Ok(ControlFlow::Continue(()))
                        }
                    });
                assert_eq!(account.character_admissions.get(), usize::from(!local));
                assert_eq!(account.release.get(), Some(Ok(!refuse)));
                if refuse {
                    assert!(
                        matches!(visited, Err(crate::ProjectionVisitError::Visitor { source })
                        if source.kind() == io::ErrorKind::InvalidData)
                    );
                    Ok(())
                } else {
                    assert!(matches!(visited, Ok(crate::Projection::Stopped)));
                    Err(io::Error::from(io::ErrorKind::Interrupted))
                }
            });
            if refuse {
                assert!(result.is_ok());
            } else {
                assert!(
                    matches!(result, Err(TypedFailureBoundaryError::Operation(source))
                    if source.kind() == io::ErrorKind::Interrupted)
                );
            }
        }
    }
}
