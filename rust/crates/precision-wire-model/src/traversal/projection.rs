use std::ops::ControlFlow;

use super::root_protocol::{child_outcome, root_protocol};
use super::{NodeVisitor, Projection, ProjectionError, WireValue};

/// Delivers exactly one declared root through the checked scoped protocol.
///
/// # Errors
/// Producer protocol violations, including nested projection faults.
pub fn project<V: WireValue + ?Sized>(
    value: &V,
    consumer: &mut NodeVisitor<'_>,
) -> Result<Projection, ProjectionError> {
    root_protocol(|deliver| value.visit_root(&mut |node| deliver(&mut || consumer(node))))
}

/// Forwards a nested value and retains its protocol fault for the enclosing projection.
pub fn visit_child<V: WireValue + ?Sized>(
    value: &V,
    visitor: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    child_outcome(project(value, visitor))
}

/// Forwards a nested value under the original source account and retains its protocol fault.
pub fn visit_child_in<V: WireValue + ?Sized>(
    context: &crate::SourceContext<'_>,
    value: &V,
    visitor: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    let progress = match context.local_source_checkpoint() {
        Ok(progress) => progress,
        Err(source) => return child_outcome(Err(source)),
    };
    if progress.is_none() {
        let projected = try_project_in(context, value, &mut |node| {
            Ok::<_, std::convert::Infallible>(visitor(node))
        });
        return child_outcome(projected.map_err(|failure| match failure {
            super::ProjectionVisitError::Projection { source } => source,
            super::ProjectionVisitError::Visitor { source } => match source {},
        }));
    }
    if matches!(progress, Some(ControlFlow::Break(()))) {
        return ControlFlow::Break(());
    }
    match project_local_child(context, value, visitor) {
        Ok(flow) => flow,
        Err(source) => child_outcome(Err(source)),
    }
}

fn project_local_child<V: WireValue + ?Sized>(
    context: &crate::SourceContext<'_>,
    value: &V,
    visitor: &mut NodeVisitor<'_>,
) -> Result<ControlFlow<()>, ProjectionError> {
    type Reply = Result<ControlFlow<()>, ProjectionError>;
    let receiver = size_of::<&crate::SourceContext<'_>>()
        + size_of::<super::WireNode<'_>>()
        + size_of::<Reply>();
    let running = super::root_protocol::local_node_root_bytes::<NodeVisitor<'_>>(receiver)?;
    // The operation is moved out of its receiving slot before the root runs.
    // Its flow survives until the admission provider completes.
    let entering = size_of::<Option<(&crate::SourceContext<'_>, &V, &mut NodeVisitor<'_>)>>();
    let provider_reply = size_of::<Option<Reply>>().max(size_of::<
        Result<ControlFlow<(), ControlFlow<()>>, ProjectionError>,
    >());
    let bytes = crate::checked_workspace_size(
        running.max(entering as u64),
        &[
            size_of::<&V>(),
            provider_reply,
            context.local_scratch_guard_bytes(),
        ],
    )?;
    let projected = context.with_local_scratch(
        bytes,
        move || {
            let projected = super::root_protocol::run_local_node_root(|root| {
                value.visit_root(&mut |node| {
                    root.deliver_admitted(|| match context.require_local_source_checkpoint() {
                        Ok(ControlFlow::Continue(())) => visitor(node),
                        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                        Err(source) => child_outcome(Err(source)),
                    })
                })
            })
            .map_err(|located| located.cause)?;
            Ok(projected.into())
        },
        std::convert::identity,
    )?;
    Ok(projected.continue_value().unwrap_or(ControlFlow::Break(())))
}

/// Checks wire delivery and retains the first fallible consumer or producer cause.
///
/// Borrowed roots cannot escape the consumer.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{try_project, WireValue};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(value: &dyn WireValue) {
///     let mut retained = None;
///     let _ = try_project(value, &mut |node| {
///         retained = Some(node);
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// Borrowed text still belongs to the callback after unpacking a node.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{WireNode, WireText, WireValue, try_project};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(value: &dyn WireValue) {
///     let mut retained = None;
///     let _ = try_project(value, &mut |node| {
///         if let WireNode::Text(WireText::Utf8(text)) = node {
///             retained = Some(text);
///         }
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// # Errors
/// Original consumer error or scoped projection refusal.
pub fn try_project<V: WireValue + ?Sized, E: std::error::Error + 'static>(
    value: &V,
    consumer: &mut impl FnMut(super::WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, super::ProjectionVisitError<E>> {
    try_project_with_context(None, value, consumer)
}

/// Checks wire delivery with traversal state admitted by the original source account.
///
/// # Errors
/// Original admission, consumer error or scoped projection refusal.
pub fn try_project_in<V: WireValue + ?Sized, E: std::error::Error + 'static>(
    context: &crate::SourceContext<'_>,
    value: &V,
    consumer: &mut impl FnMut(super::WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, super::ProjectionVisitError<E>> {
    use super::ProjectionVisitError;

    match context
        .local_source_checkpoint()
        .map_err(|source| ProjectionVisitError::Projection { source })?
    {
        Some(ControlFlow::Continue(())) => return try_project_locally(context, value, consumer),
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    try_project_with_context(Some(context), value, consumer)
}

/// Delivers one concrete character-text root under its original source account.
///
/// The consumer still visits the represented characters through the source
/// context. The declared text is already the root, so no producer callback
/// can omit or repeat that root.
///
/// # Errors
/// Original source, projection, or consumer refusal.
#[doc(hidden)]
pub fn try_project_character_text_in<E, Consumer>(
    context: &crate::SourceContext<'_>,
    characters: &dyn crate::WireCharacters,
    consumer: &mut Consumer,
) -> Result<Projection, super::ProjectionVisitError<E>>
where
    E: std::error::Error + 'static,
    Consumer: FnMut(&dyn crate::WireCharacters) -> Result<ControlFlow<()>, E>,
{
    try_project_text_scalar_in::<_, E, _, true>(context, characters, consumer)
}

/// Delivers one proved UTF-8 text root under its original source account.
///
/// # Errors
/// Original source, projection, or consumer refusal.
#[doc(hidden)]
pub fn try_project_utf8_text_in<E, Consumer>(
    context: &crate::SourceContext<'_>,
    text: &str,
    consumer: &mut Consumer,
) -> Result<Projection, super::ProjectionVisitError<E>>
where
    E: std::error::Error + 'static,
    Consumer: FnMut(&str) -> Result<ControlFlow<()>, E>,
{
    try_project_text_scalar_in::<_, E, _, false>(context, text, consumer)
}

fn try_project_text_scalar_in<Text: Copy, E, Consumer, const LEND_CHARACTERS: bool>(
    context: &crate::SourceContext<'_>,
    text: Text,
    consumer: &mut Consumer,
) -> Result<Projection, super::ProjectionVisitError<E>>
where
    E: std::error::Error + 'static,
    Consumer: FnMut(Text) -> Result<ControlFlow<()>, E>,
{
    fn pending_bytes<Operation>(_: &Operation) -> usize {
        size_of::<Option<Operation>>()
    }
    use super::typed_failure_scope::TypedFailureScope;
    use super::{ProjectionVisitError, root_scope::RootScope};

    let projection = |source| ProjectionVisitError::Projection { source };
    let local = match context.local_source_checkpoint().map_err(projection)? {
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Some(ControlFlow::Continue(())) => true,
        None => false,
    };
    let _root = RootScope::enter();
    let mut typed = TypedFailureScope::new();
    let operation = || {
        if local
            && context
                .require_local_source_checkpoint()
                .map_err(projection)?
                .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let mut failure = None;
        let projected = super::root_protocol::run_local_node_root(|root| {
            root.deliver_admitted(|| {
                if local {
                    match context.require_local_source_checkpoint() {
                        Ok(ControlFlow::Continue(())) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => return child_outcome(Err(source)),
                    }
                }
                let result = {
                    // This root has no callback result until the characters
                    // finish. The original source account can use that space.
                    if LEND_CHARACTERS
                        && let Some(loan) = crate::source::PublicationScope::enter_nested_text(
                            context,
                            vacant_character_root_reply::<E>(),
                        )
                    {
                        let received = consumer(text);
                        drop(loan);
                        received
                    } else {
                        consumer(text)
                    }
                };
                match result {
                    Ok(flow) => flow,
                    Err(source) => {
                        failure = select_projection_failure(&mut typed, source);
                        ControlFlow::Break(())
                    }
                }
            })
        });
        match failure {
            Some(source) => Err(source),
            None => projected.map_err(|located| projection(located.cause)),
        }
    };
    let (selecting, returning, checking) = character_root_reply_bytes::<E>();
    let receiver =
        size_of::<(&crate::SourceContext<'_>, Text, &mut Consumer)>() + selecting + checking;
    let active = super::root_protocol::local_node_root_bytes::<()>(receiver)
        .and_then(|bytes| {
            usize::try_from(bytes).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
        })
        .map_err(projection)?;
    let resident = crate::checked_workspace_size(
        0,
        &[
            size_of::<RootScope>(),
            size_of::<TypedFailureScope>(),
            context.local_scratch_guard_bytes(),
            size_of::<bool>(),
        ],
    )
    .map_err(projection)?;
    // The result slot is empty while the account admits the continuation.
    // The same space can hold its completed preparation and then the typed
    // reply. The initial operation moves into the concrete root.
    let preparing = crate::checked_workspace_size(
        resident,
        &[pending_bytes(&operation), size_of::<Option<()>>()],
    )
    .map_err(projection)?;
    let active =
        crate::checked_workspace_size(resident, &[active, returning]).map_err(projection)?;
    let visited = context.with_local_scratch_phases(
        preparing,
        active.saturating_sub(preparing),
        operation,
        projection,
    )?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}

fn character_root_reply_bytes<E: std::error::Error + 'static>() -> (usize, usize, usize) {
    use super::{ProjectionVisitError, typed_failure_scope::FailureCapture};
    type Outcome<E> = Result<Projection, ProjectionVisitError<E>>;
    let returning = size_of::<Option<Outcome<E>>>().max(size_of::<
        Result<ControlFlow<(), Projection>, ProjectionVisitError<E>>,
    >());
    let selecting =
        size_of::<(Result<ControlFlow<()>, E>, FailureCapture)>().max(size_of::<Outcome<E>>());
    (
        selecting,
        returning,
        size_of::<Result<ControlFlow<()>, ProjectionError>>(),
    )
}

fn vacant_character_root_reply<E: std::error::Error + 'static>() -> usize {
    let (selecting, returning, checking) = character_root_reply_bytes::<E>();
    // The sizing word is consumed when the publication scope is built.
    // Only the two vacant result tags remain alongside that scope.
    selecting + returning + checking - size_of::<[Option<()>; 2]>()
}

fn try_project_locally<V, Consumer, E>(
    context: &crate::SourceContext<'_>,
    value: &V,
    consumer: &mut Consumer,
) -> Result<Projection, super::ProjectionVisitError<E>>
where
    V: WireValue + ?Sized,
    Consumer: FnMut(super::WireNode<'_>) -> Result<ControlFlow<()>, E>,
    E: std::error::Error + 'static,
{
    use super::typed_failure_scope::TypedFailureScope;
    use super::{ProjectionVisitError, WireNode, root_scope};
    use std::convert::Infallible;

    type Outcome<E> = Result<Projection, ProjectionVisitError<E>>;
    let _root = root_scope::RootScope::enter();
    let projection = |source| ProjectionVisitError::Projection {
        source: root_scope::record_fault(source),
    };
    let bytes = super::root_protocol::local_root_workspace_bytes::<Infallible>()
        .and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    size_of::<&V>(),
                    size_of::<&mut Consumer>(),
                    size_of::<(&V, &mut Consumer, &crate::SourceContext<'_>)>(),
                    size_of::<Option<TypedFailureScope>>(),
                    size_of::<Option<E>>(),
                    size_of::<&mut NodeVisitor<'_>>(),
                    size_of::<WireNode<'_>>(),
                    size_of::<Result<ControlFlow<()>, E>>(),
                    size_of::<Result<ControlFlow<()>, ProjectionError>>(),
                    size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>(),
                    size_of::<Option<Outcome<E>>>(),
                    size_of::<Result<ControlFlow<(), Projection>, ProjectionVisitError<E>>>(),
                ],
            )
        })
        .map_err(projection)?;
    let mut typed_failure = None;
    let visited = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let typed_failure = typed_failure.insert(TypedFailureScope::new());
            let mut failure = None;
            let projected = project(value, &mut |node| {
                match context.require_local_source_checkpoint() {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                    Err(source) => return child_outcome(Err(source)),
                }
                match consumer(node) {
                    Ok(flow) => flow,
                    Err(source) => {
                        if matches!(typed_failure.capture(), Ok(true)) {
                            failure = Some(source);
                        }
                        ControlFlow::Break(())
                    }
                }
            });
            match failure {
                Some(source) => Err(ProjectionVisitError::Visitor { source }),
                None => projected.map_err(projection),
            }
        },
        projection,
    )?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}

fn try_project_with_context<V: WireValue + ?Sized, E: std::error::Error + 'static>(
    context: Option<&crate::SourceContext<'_>>,
    value: &V,
    consumer: &mut impl FnMut(super::WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, super::ProjectionVisitError<E>> {
    type ScopedReceipt<'account> = crate::ScopedSourceScratchReceipt<'account>;
    type Receipt<'account> = Result<ScopedReceipt<'account>, crate::ScratchRefusal>;
    type Tentative<'account> = Result<Option<ScopedReceipt<'account>>, crate::ScratchRefusal>;
    use super::typed_failure_scope::{FailureCapture, TypedFailureScope};

    type Outcome<E> = Result<Projection, super::ProjectionVisitError<E>>;
    let check = || -> Result<ControlFlow<()>, super::ProjectionVisitError<E>> {
        super::projection_checkpoint()
            .map_err(|source| super::ProjectionVisitError::Projection { source })
    };
    if check()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let awaiting = size_of::<Result<ControlFlow<(), Tentative<'_>>, ProjectionError>>()
        .max(size_of::<Option<Receipt<'_>>>());
    // The producer can deliver only one root. Its callback either installs
    // the selected cause into the final slot or leaves it empty for completion.
    let selecting = size_of::<(Result<ControlFlow<()>, E>, FailureCapture)>()
        .max(size_of::<Option<ProjectionError>>())
        .max(size_of::<Outcome<E>>());
    let running = crate::checked_workspace_size(
        selecting as u64,
        &[
            size_of::<TypedFailureScope>(),
            size_of::<Option<ScopedReceipt<'_>>>(),
        ],
    )
    .map_err(|source| super::ProjectionVisitError::Projection { source })?;
    let bytes = running.max(awaiting as u64);
    let admission = context
        .map(|context| context.reserve_scoped(1, bytes))
        .transpose();
    let admission = match super::projection_checkpoint_after(admission) {
        Ok(ControlFlow::Continue(admission)) => admission,
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return Err(super::ProjectionVisitError::Projection { source }),
    };
    let _scope = admission.map_err(|source| super::ProjectionVisitError::Projection {
        source: source.into(),
    })?;
    let mut typed_failure = TypedFailureScope::new();
    let projection_failure = |source| super::ProjectionVisitError::Projection { source };
    // Both admissions prepare their receipts before constructing the public
    // reply. They reuse its workspace in succession and keep separate guards.
    let ControlFlow::Continue(_return_reservation) =
        super::root_protocol::admit_mapped_return(context, selecting)
            .map_err(projection_failure)?
    else {
        return Ok(Projection::Stopped);
    };
    let ControlFlow::Continue(projection_reply) =
        super::root_protocol::admit_bound_projection_return::<std::convert::Infallible>(
            context, selecting,
        )
        .map_err(projection_failure)?
    else {
        return Ok(Projection::Stopped);
    };
    let mut outcome = Ok(Projection::Stopped);
    let (projected, _projection_reservation) =
        super::root_protocol::try_root_protocol_in_bound_return(projection_reply, |deliver| {
            Ok::<_, std::convert::Infallible>(value.visit_root(&mut |node| {
                deliver(&mut || match consumer(node) {
                    Ok(flow) => flow,
                    Err(source) => {
                        if let Some(source) = select_projection_failure(&mut typed_failure, source)
                        {
                            outcome = Err(source);
                        }
                        ControlFlow::Break(())
                    }
                })
            }))
        });
    // Convert before the projection grant retires. Only the public result
    // survives its release, under the original caller's slot.
    outcome.and_then(|_| match projected {
        Ok(Ok(projection)) => Ok(projection),
        Ok(Err(never)) => match never {},
        Err(source) => Err(super::ProjectionVisitError::Projection { source }),
    })
}

#[expect(
    clippy::expect_used,
    reason = "delivery preserves its known original root fault"
)]
fn select_projection_failure<E: std::error::Error + 'static>(
    typed: &mut super::typed_failure_scope::TypedFailureScope,
    source: E,
) -> Option<super::ProjectionVisitError<E>> {
    use super::{ProjectionVisitError, typed_failure_scope::FailureCapture};

    match typed.select_capture() {
        FailureCapture::Claimed => Some(ProjectionVisitError::Visitor { source }),
        FailureCapture::AlreadyClaimed => None,
        FailureCapture::ProtocolFault => {
            // Dropping the rejected error can reenter the same active root.
            drop(source);
            let source =
                super::root_scope::pending_fault().expect("delivery keeps the root scope active");
            Some(ProjectionVisitError::Projection { source })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};
    use std::{cell::Cell, convert::Infallible};

    #[test]
    fn raw_projection_keeps_the_first_protocol_fault_during_consumer_drop() {
        use crate::traversal::root_scope::record_fault;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        #[derive(Debug, thiserror::Error)]
        #[error("consumer refused the root")]
        struct Refusal(Arc<AtomicBool>);

        impl Drop for Refusal {
            fn drop(&mut self) {
                let fault = record_fault(ProjectionError::ProducerStopped);
                self.0
                    .store(fault == ProjectionError::ZeroRoot, Ordering::Relaxed);
            }
        }

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let observed = Arc::new(AtomicBool::new(false));
        let result = try_project_in(&context, &true, &mut |_| {
            record_fault(ProjectionError::ZeroRoot);
            Err(Refusal(Arc::clone(&observed)))
        });
        assert!(matches!(
            result,
            Err(crate::ProjectionVisitError::Projection {
                source: ProjectionError::ZeroRoot,
            })
        ));
        assert!(observed.load(Ordering::Relaxed));
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn raw_projection_preserves_both_return_admissions_and_the_consumer_cause() {
        #[derive(Debug)]
        struct RawAccount {
            admissions: Cell<usize>,
            memory: LimitedScratchAccount,
        }

        impl ScratchAccount for RawAccount {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                self.admissions.set(self.admissions.get() + 1);
                self.memory.reserve(count, size)
            }

            fn release(&self, token: ReleaseToken, count: u64, size: u64) {
                self.memory.release(token, count, size);
            }

            fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
                self.memory.admit_entries(count)
            }
        }

        #[derive(Debug)]
        struct BeforeDelivery<'account> {
            account: &'account RawAccount,
            observed: Cell<usize>,
        }

        impl WireValue for BeforeDelivery<'_> {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                self.observed.set(self.account.admissions.get());
                visitor(crate::WireNode::Boolean(true))
            }
        }

        let account = RawAccount {
            admissions: Cell::new(0),
            memory: LimitedScratchAccount::new(u64::MAX),
        };
        let context = crate::SourceContext::charged(&account);
        let value = BeforeDelivery {
            account: &account,
            observed: Cell::new(0),
        };
        let result = try_project_in(&context, &value, &mut |_| {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        });
        assert!(
            matches!(result, Err(crate::ProjectionVisitError::Visitor { source })
            if source.kind() == std::io::ErrorKind::BrokenPipe)
        );
        // The visitor's account sees the invocation, both return admissions,
        // and the four protocol slots before the producer can deliver.
        assert_eq!(value.observed.get(), 7);
        assert_eq!(account.memory.retained(), 0);
    }

    #[derive(Debug)]
    struct Account {
        stopped: Cell<bool>,
        memory: LimitedScratchAccount,
    }
    impl ScratchAccount for Account {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(if self.stopped.get() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }
        fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.memory.reserve(count, size)
        }
        fn release(&self, token: ReleaseToken, count: u64, size: u64) {
            self.memory.release(token, count, size);
        }
        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.memory.admit_entries(count)
        }
    }

    impl WireValue for StoppedProducer {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Break(())
        }
    }
    #[derive(Debug)]
    struct StoppedProducer;
    use crate::{
        CharacterVisitor, ModelOperation, ModelVisitor, SourceContext,
        SourceDiagnosticFinalizationError, SourceDiagnosticVisitor, SourceModel, SourceNode,
        WireCharacters, WireNode, WireText,
    };

    #[derive(Debug)]
    struct Producer<'a>(&'a Cell<bool>);
    impl WireValue for Producer<'_> {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            self.0.set(true);
            visitor(WireNode::Boolean(false))
        }
    }
    impl WireCharacters for Producer<'_> {
        fn utf8_len(&self) -> usize {
            self.0.set(true);
            0
        }
        fn visit_characters(&self, _: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }

    struct Model;
    impl SourceModel for Model {
        type Error = Infallible;

        fn visit_source_failure_diagnostics(
            source: &mut Infallible,
            _: &mut SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
            match *source {}
        }

        fn with_source(
            _: &ModelOperation<'_, '_, '_, Infallible>,
            source: SourceNode<'_>,
            visitor: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Infallible> {
            let SourceNode::Text(text) = source else {
                panic!("test text source")
            };
            assert_eq!(text.utf8_len(), 0);
            Ok(visitor(&false).into())
        }
    }

    #[test]
    fn local_source_checkpoint_prevents_child_and_model_consumer_effects() {
        let account = Account {
            stopped: Cell::new(false),
            memory: LimitedScratchAccount::new(u64::MAX),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 16).unwrap();
        let producer = Producer(&account.stopped);
        assert!(
            visit_child_in(&context, &producer, &mut |_| panic!(
                "consumer after execution stop"
            ))
            .is_break()
        );
        assert!(account.stopped.replace(false));
        let projected = try_project_in::<_, Infallible>(&context, &producer, &mut |_| {
            panic!("fallible consumer after execution stop")
        })
        .unwrap();
        assert_eq!(projected, Projection::Stopped);
        assert!(account.stopped.replace(false));
        let projected =
            try_project_in::<_, Infallible>(&context, &true, &mut |_| Ok(ControlFlow::Break(())))
                .unwrap();
        assert_eq!(projected, Projection::Stopped);
        let failure = try_project_in(&context, &true, &mut |_| {
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        })
        .unwrap_err();
        assert!(
            matches!(failure, crate::ProjectionVisitError::Visitor { source }
            if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        let limited = Account {
            stopped: Cell::new(false),
            memory: LimitedScratchAccount::new(0),
        };
        let denied = try_project_in::<_, Infallible>(
            &SourceContext::charged(&limited),
            &Producer(&limited.stopped),
            &mut |_| panic!("fallible consumer after admission refusal"),
        );
        assert!(matches!(
            denied,
            Err(crate::ProjectionVisitError::Projection {
                source: ProjectionError::Scratch(_),
            })
        ));
        assert!(!limited.stopped.get());
        assert_eq!(limited.memory.retained(), 0);
        let producer_refusal =
            try_project_in::<_, Infallible>(&context, &StoppedProducer, &mut |_| {
                panic!("producer stopped before delivery")
            });
        assert!(matches!(
            producer_refusal,
            Err(crate::ProjectionVisitError::Projection {
                source: ProjectionError::ProducerStopped,
            })
        ));
        let source = SourceNode::Text(WireText::Characters(&producer));
        let projected = crate::try_project_local_model_source::<Model, Infallible>(
            &context,
            source,
            &mut |_| panic!("model consumer after execution stop"),
        )
        .unwrap();
        assert_eq!(projected, Projection::Stopped);
        assert!(account.stopped.get());
        assert_eq!(account.memory.retained(), 16);
        drop(sibling);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn local_child_and_source_preserve_the_first_root_fault() {
        #[derive(Debug)]
        struct TwoRoots;

        impl WireValue for TwoRoots {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(crate::WireNode::Boolean(true))?;
                visitor(crate::WireNode::Boolean(false))
            }
        }

        impl crate::SourceValue for TwoRoots {
            fn visit_source_root(&self, visitor: &mut crate::SourceVisitor<'_>) -> ControlFlow<()> {
                visitor(crate::SourceNode::Boolean(true))?;
                visitor(crate::SourceNode::Boolean(false))
            }
        }

        let account = Account {
            stopped: Cell::new(false),
            memory: LimitedScratchAccount::new(u64::MAX),
        };
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let mut calls = 0;
        let projected = project(&true, &mut |_| {
            visit_child_in(&context, &TwoRoots, &mut |_| {
                calls += 1;
                ControlFlow::Continue(())
            })
        });
        assert_eq!(projected, Err(ProjectionError::RepeatedRoot));
        assert_eq!(calls, 1);
        let projected = crate::try_project_local_source(&context, &TwoRoots, &mut |_| {
            calls += 1;
            ControlFlow::Continue(())
        });
        assert_eq!(projected, Err(ProjectionError::RepeatedRoot));
        assert_eq!(calls, 2);
        assert_eq!(account.memory.retained(), 1);
        drop(sibling);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn admitted_projection_refuses_before_delivery_and_preserves_sibling() {
        for limit in [1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = crate::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let mut delivered = false;
            let outcome = try_project_in(&context, &true, &mut |_| {
                delivered = true;
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            });
            if limit == 1 {
                assert!(matches!(
                    outcome,
                    Err(super::super::ProjectionVisitError::Projection {
                        source: ProjectionError::Scratch(_)
                    })
                ));
                assert!(!delivered);
            } else {
                assert!(matches!(outcome, Ok(Projection::Completed)));
                assert!(delivered);
            }
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn admitted_projection_preserves_the_original_consumer_error() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = try_project_in(&context, &true, &mut |_| {
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(super::super::ProjectionVisitError::Visitor { source }) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn admitted_child_propagates_refusal_before_delivery_and_preserves_sibling() {
        for limit in [1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = crate::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let mut delivered = false;
            let projected = project(&true, &mut |_| {
                visit_child_in(&context, &false, &mut |_| {
                    delivered = true;
                    ControlFlow::Continue(())
                })
            });
            if limit == 1 {
                assert!(matches!(projected, Err(ProjectionError::Scratch(_))));
                assert!(!delivered);
            } else {
                assert!(matches!(projected, Ok(Projection::Completed)));
                assert!(delivered);
            }
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }
}
