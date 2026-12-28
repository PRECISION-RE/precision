#![expect(
    clippy::expect_used,
    reason = "each slot is filled while it can be reached: a drop takes it, and a lease holds the diagnostic alone"
)]

use std::{
    alloc::Layout,
    error::Error,
    fmt,
    ops::ControlFlow,
    sync::{Mutex, atomic::AtomicUsize},
};

use triomphe::{Arc, UniqueArc};
use unsize::{CoerceUnsize, Coercion};

use super::{
    ScratchRefusal, SourceContext, SourceDiagnosticCustody, SourceDiagnosticFinalizationError,
    SourceDiagnosticVisitor,
};

/// Visits managed diagnostics inside one typed failure.
pub type SourceDiagnosticTraversal<E> =
    fn(
        &mut E,
        &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError>;

trait DiagnosticValue: Error + Send + Sync {
    fn original(&self) -> &(dyn Error + 'static);
    fn visit_diagnostics(
        &mut self,
        visitor: &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError>;
}

struct DiagnosticHolder<E, Traversal> {
    value: Option<E>,
    traversal: Traversal,
}

impl<E: fmt::Debug, Traversal> fmt::Debug for DiagnosticHolder<E, Traversal> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiagnosticHolder")
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
}

impl<E: Error + 'static, Traversal> fmt::Display for DiagnosticHolder<E, Traversal> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(
            self.value.as_ref().expect("initialized diagnostic"),
            formatter,
        )
    }
}

impl<E: Error + 'static, Traversal> Error for DiagnosticHolder<E, Traversal> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.value.as_ref().map(|source| source as &dyn Error)
    }
}

impl<E, Traversal> DiagnosticValue for DiagnosticHolder<E, Traversal>
where
    E: Error + Send + Sync + 'static,
    Traversal: Fn(
            &mut E,
            &mut SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError>
        + Send
        + Sync
        + 'static,
{
    fn original(&self) -> &(dyn Error + 'static) {
        self.value.as_ref().expect("initialized diagnostic")
    }

    fn visit_diagnostics(
        &mut self,
        visitor: &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
        (self.traversal)(
            self.value.as_mut().expect("initialized diagnostic"),
            visitor,
        )
    }
}

enum DiagnosticPayload {
    Raw(Arc<dyn DiagnosticValue>),
    Owned(OwnedDiagnostic),
}

struct DiagnosticBacking {
    payload: Option<Arc<dyn DiagnosticValue>>,
    custody: Mutex<Option<SourceDiagnosticCustody>>,
}

impl Drop for DiagnosticBacking {
    fn drop(&mut self) {
        drop(self.payload.take());
    }
}

struct OwnedDiagnostic {
    inner: Option<Arc<Option<DiagnosticBacking>>>,
}

impl OwnedDiagnostic {
    fn backing(&self) -> &DiagnosticBacking {
        self.inner
            .as_ref()
            .expect("live diagnostic backing")
            .as_ref()
            .as_ref()
            .expect("initialized diagnostic backing")
    }

    fn backing_mut(&mut self) -> Result<&mut DiagnosticBacking, SourceDiagnosticFinalizationError> {
        let backing = Arc::get_mut(self.inner.as_mut().expect("live diagnostic backing"))
            .ok_or(SourceDiagnosticFinalizationError::SharedOwner)?;
        Ok(backing.as_mut().expect("initialized diagnostic backing"))
    }

    fn share(&self) -> Self {
        Self {
            inner: Some(Arc::clone(
                self.inner.as_ref().expect("live diagnostic backing"),
            )),
        }
    }

    fn lease(&self) -> SourceDiagnosticLease {
        let custody = self
            .backing()
            .custody
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .expect("unique diagnostic custody");
        SourceDiagnosticLease {
            owner: self.share(),
            custody: Some(custody),
        }
    }
}

impl Drop for OwnedDiagnostic {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take()
            && let Some(unique) = Arc::into_unique(inner)
        {
            drop(UniqueArc::into_inner(unique));
        }
    }
}

/// Exclusive custody lease retaining its complete diagnostic backing.
pub struct SourceDiagnosticLease {
    owner: OwnedDiagnostic,
    custody: Option<SourceDiagnosticCustody>,
}

impl SourceDiagnosticLease {
    /// Borrows the exact owner transferred by the original provider.
    ///
    /// The lease keeps the complete diagnostic backing alive during this borrow.
    ///
    /// # Errors
    /// An additional provider handle prevents exclusive access.
    ///
    /// # Panics
    /// Never: the lease holds its custody until it is dropped.
    pub fn provider_owner_mut(
        &mut self,
    ) -> Result<&mut (dyn std::any::Any + Send + Sync), SourceDiagnosticFinalizationError> {
        self.custody
            .as_mut()
            .expect("live diagnostic lease")
            .owner_mut()
    }
}

impl fmt::Debug for SourceDiagnosticLease {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceDiagnosticLease")
            .finish_non_exhaustive()
    }
}

impl Drop for SourceDiagnosticLease {
    fn drop(&mut self) {
        if let Some(custody) = self.custody.take() {
            let mut slot = self
                .owner
                .backing()
                .custody
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(slot.is_none(), "diagnostic custody already restored");
            *slot = Some(custody);
        }
    }
}

/// Original diagnostic and any independently owned source custody.
pub struct SourceDiagnosticCause {
    payload: Option<DiagnosticPayload>,
}

impl SourceDiagnosticCause {
    fn original(&self) -> &(dyn Error + 'static) {
        match self.payload.as_ref().expect("live diagnostic") {
            DiagnosticPayload::Raw(value) => value.original(),
            DiagnosticPayload::Owned(value) => value
                .backing()
                .payload
                .as_ref()
                .expect("live diagnostic payload")
                .original(),
        }
    }

    /// Visits nested diagnostics and leases this owner's original custody.
    ///
    /// The enclosing operation selects the original cause and governs prior stops.
    /// The visitor returns a stop before any later custody is visited.
    ///
    /// # Errors
    /// Original visitor or ownership refusal.
    ///
    /// # Panics
    /// Never: the cause holds its payload until it is dropped.
    pub fn visit_diagnostics(
        &mut self,
        visitor: &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
        match self.payload.as_mut().expect("live diagnostic") {
            DiagnosticPayload::Raw(value) => Arc::get_mut(value)
                .ok_or(SourceDiagnosticFinalizationError::SharedOwner)?
                .visit_diagnostics(visitor),
            DiagnosticPayload::Owned(value) => {
                let payload = value
                    .backing_mut()?
                    .payload
                    .as_mut()
                    .expect("live diagnostic payload");
                let nested = Arc::get_mut(payload)
                    .ok_or(SourceDiagnosticFinalizationError::SharedOwner)?
                    .visit_diagnostics(visitor)?;
                if nested.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                visitor(value.lease())
            }
        }
    }
}

impl fmt::Debug for SourceDiagnosticCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.original(), formatter)
    }
}

impl fmt::Display for SourceDiagnosticCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.original(), formatter)
    }
}

impl Error for SourceDiagnosticCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.original())
    }
}

impl Drop for SourceDiagnosticCause {
    fn drop(&mut self) {
        drop(self.payload.take());
    }
}

/// Original refusal while preparing a typed source diagnostic.
#[derive(Debug, thiserror::Error)]
pub enum SourceDiagnosticPreparationError {
    /// The combined diagnostic allocation layout cannot be represented.
    #[error("source diagnostic allocation layout cannot be represented")]
    Layout,
    /// The provider refused the original diagnostic admission.
    #[error("source diagnostic admission refused")]
    Scratch(#[source] ScratchRefusal),
    /// The original allocator refused the admitted holder.
    #[error("source diagnostic holder allocation failed")]
    Allocation(#[source] triomphe::AllocError),
    /// The original allocator refused the admitted shared backing.
    #[error("source diagnostic backing allocation failed")]
    BackingAllocation(#[source] triomphe::AllocError),
    /// Original scoped projection refusal.
    #[error("source diagnostic preparation projection failed")]
    Projection(#[source] crate::ProjectionError),
}

enum Preparation<E, Traversal> {
    Raw(UniqueArc<DiagnosticHolder<E, Traversal>>),
    Owned(
        UniqueArc<DiagnosticHolder<E, Traversal>>,
        UniqueArc<Option<DiagnosticBacking>>,
        SourceDiagnosticCustody,
    ),
}

/// Typed destination prepared before its original diagnostic can be produced.
pub struct SourceDiagnosticPreparation<E, Traversal = SourceDiagnosticTraversal<E>> {
    preparation: Preparation<E, Traversal>,
}

impl<E, Traversal> fmt::Debug for SourceDiagnosticPreparation<E, Traversal> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceDiagnosticPreparation")
            .finish_non_exhaustive()
    }
}

impl<E, Traversal> SourceDiagnosticPreparation<E, Traversal>
where
    E: Error + Send + Sync + 'static,
    Traversal: Fn(
            &mut E,
            &mut SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError>
        + Send
        + Sync
        + 'static,
{
    /// Bytes for the concrete preparation attempt and its result handoff.
    ///
    /// # Errors
    /// The concrete frame cannot be represented by the source account.
    pub fn bootstrap_bytes<State>() -> Result<u64, crate::ProjectionError> {
        crate::checked_workspace_size(
            Self::prepare_workspace_bytes::<State>()?,
            &[size_of::<Option<Self>>()],
        )
    }

    /// Temporary preparation workspace when the caller already admits its receiving slot.
    ///
    /// # Errors
    /// The concrete frame cannot be represented by the source account.
    pub fn prepare_workspace_bytes<State>() -> Result<u64, crate::ProjectionError> {
        // TODO: Complete nested provider, refusal and release-reentry overlap.
        const {
            crate::checked_workspace_size(
                0,
                &[
                    size_of::<State>(),
                    size_of::<&mut State>(),
                    size_of::<Traversal>(),
                    size_of::<fn(&mut State, SourceDiagnosticPreparationError)>(),
                    size_of::<fn(&mut State) -> ControlFlow<()>>(),
                    size_of::<Layout>(),
                    size_of::<Option<Layout>>(),
                    size_of::<Option<u64>>(),
                    size_of::<Result<Option<SourceDiagnosticCustody>, ScratchRefusal>>(),
                    size_of::<Option<SourceDiagnosticCustody>>(),
                    size_of::<
                        Result<UniqueArc<DiagnosticHolder<E, Traversal>>, triomphe::AllocError>,
                    >(),
                    size_of::<UniqueArc<DiagnosticHolder<E, Traversal>>>(),
                    size_of::<Result<UniqueArc<Option<DiagnosticBacking>>, triomphe::AllocError>>(),
                    size_of::<UniqueArc<Option<DiagnosticBacking>>>(),
                    size_of::<Self>(),
                    size_of::<Option<Self>>(),
                ],
            )
        }
    }

    /// Prepares the typed destination under the source provider's contract.
    ///
    /// The caller admits the preparation, result, callbacks and destination frames.
    /// A stopped operation or a selected refusal returns None.
    pub fn prepare_with<State>(
        context: &SourceContext<'_>,
        traversal: Traversal,
        state: &mut State,
        select: fn(&mut State, SourceDiagnosticPreparationError),
        check: fn(&mut State) -> ControlFlow<()>,
    ) -> Option<Self> {
        if check(state).is_break() {
            return None;
        }
        let bytes = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<DiagnosticHolder<E, Traversal>>())
            .ok()
            .and_then(|(holder, _)| {
                Layout::new::<AtomicUsize>()
                    .extend(Layout::new::<Option<DiagnosticBacking>>())
                    .ok()
                    .and_then(|(backing, _)| {
                        holder
                            .pad_to_align()
                            .size()
                            .checked_add(backing.pad_to_align().size())
                    })
            })
            .and_then(|bytes| u64::try_from(bytes).ok());
        let Some(bytes) = bytes else {
            select(state, SourceDiagnosticPreparationError::Layout);
            return None;
        };
        let custody = match context.prepare_diagnostic(1, bytes) {
            Ok(custody) => custody,
            Err(source) => {
                select(state, SourceDiagnosticPreparationError::Scratch(source));
                return None;
            }
        };
        if check(state).is_break() {
            return None;
        }
        let holder = match UniqueArc::try_new(DiagnosticHolder {
            value: None,
            traversal,
        }) {
            Ok(holder) => holder,
            Err(source) => {
                select(state, SourceDiagnosticPreparationError::Allocation(source));
                return None;
            }
        };
        if check(state).is_break() {
            return None;
        }
        let Some(custody) = custody else {
            return Some(Self {
                preparation: Preparation::Raw(holder),
            });
        };
        let backing = match UniqueArc::try_new(None) {
            Ok(backing) => backing,
            Err(source) => {
                select(
                    state,
                    SourceDiagnosticPreparationError::BackingAllocation(source),
                );
                return None;
            }
        };
        if check(state).is_break() {
            return None;
        }
        Some(Self {
            preparation: Preparation::Owned(holder, backing, custody),
        })
    }

    /// Retains the exact original diagnostic in its prepared destination.
    // TODO: Admit the concrete backing and return handoff at the governed caller.
    #[must_use]
    pub fn retain(self, source: E) -> SourceDiagnosticCause {
        match self.preparation {
            Preparation::Raw(mut holder) => {
                holder.value = Some(source);
                SourceDiagnosticCause {
                    payload: Some(DiagnosticPayload::Raw(
                        holder.shareable().unsize(Coercion!(to dyn DiagnosticValue)),
                    )),
                }
            }
            Preparation::Owned(mut holder, mut backing, custody) => {
                holder.value = Some(source);
                let holder = holder.shareable().unsize(Coercion!(to dyn DiagnosticValue));
                *backing = Some(DiagnosticBacking {
                    payload: Some(holder),
                    custody: Mutex::new(Some(custody)),
                });
                SourceDiagnosticCause {
                    payload: Some(DiagnosticPayload::Owned(OwnedDiagnostic {
                        inner: Some(backing.shareable()),
                    })),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc as Shared,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct Original(Shared<AtomicUsize>);
    impl fmt::Display for Original {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("original diagnostic")
        }
    }
    impl Error for Original {}
    impl Drop for Original {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn finalize(
        _: &mut Original,
        _: &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }
    fn select(
        slot: &mut Option<SourceDiagnosticPreparationError>,
        source: SourceDiagnosticPreparationError,
    ) {
        *slot = Some(source);
    }
    fn proceed(_: &mut Option<SourceDiagnosticPreparationError>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn traversal_with_model(
        model: SourceDiagnosticTraversal<Original>,
    ) -> impl Fn(
        &mut Original,
        &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError>
    + Send
    + Sync
    + 'static {
        move |source, visitor| model(source, visitor)
    }

    #[test]
    fn prepared_callable_keeps_the_actual_typed_model_traversal() {
        let drops = Shared::new(AtomicUsize::new(0));
        let mut failure = None;
        let traversal = traversal_with_model(finalize);
        let prepared = SourceDiagnosticPreparation::<Original, _>::prepare_with(
            &SourceContext::refusing(),
            traversal,
            &mut failure,
            select,
            proceed,
        )
        .expect("raw diagnostic preparation");
        let mut cause = prepared.retain(Original(Shared::clone(&drops)));
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| panic!("the leaf owns no custody")),
            Ok(ControlFlow::Continue(()))
        ));
        assert!(cause.source().unwrap().is::<Original>());
        drop(cause);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn raw_provider_retains_original_error_without_inventing_custody() {
        let drops = Shared::new(AtomicUsize::new(0));
        let mut failure = None;
        let prepared = SourceDiagnosticPreparation::<Original>::prepare_with(
            &SourceContext::refusing(),
            finalize,
            &mut failure,
            select,
            proceed,
        )
        .expect("raw diagnostic preparation");
        let mut cause = prepared.retain(Original(Shared::clone(&drops)));
        assert!(cause.source().unwrap().is::<Original>());
        let mut calls = 0;
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| {
                calls += 1;
                Ok(ControlFlow::Continue(()))
            }),
            Ok(ControlFlow::Continue(()))
        ));
        assert_eq!(calls, 0);
        assert!(failure.is_none());
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(cause);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn prepared_diagnostic_drops_its_original_before_its_custody() {
        impl fmt::Display for Nested {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("nested diagnostic")
            }
        }
        impl Error for Nested {
            fn source(&self) -> Option<&(dyn Error + 'static)> {
                Some(&self.0)
            }
        }
        fn nested(
            source: &mut Nested,
            visitor: &mut SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
            source.0.visit_diagnostics(visitor)
        }
        #[derive(Debug)]
        struct Nested(SourceDiagnosticCause);
        #[derive(Debug)]
        struct CustodyMarker(Shared<AtomicUsize>);
        impl Drop for CustodyMarker {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        #[derive(Debug)]
        struct Provider(Shared<AtomicUsize>);
        impl super::super::ScratchAccount for Provider {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: super::super::ReleaseToken, _: u64, _: u64) {}
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
            fn prepare_diagnostic(
                &self,
                _: u64,
                _: u64,
            ) -> Result<Option<super::super::SourceDiagnosticParts>, ScratchRefusal> {
                fn retire(owner: Arc<dyn std::any::Any + Send + Sync>) {
                    drop(owner);
                }
                let owner = Arc::new(CustodyMarker(Shared::clone(&self.0)))
                    .unsize(Coercion!(to dyn std::any::Any + Send + Sync));
                Ok(Some((owner, retire)))
            }
        }
        #[derive(Debug)]
        struct Ordered(Shared<AtomicUsize>, Shared<AtomicUsize>);
        impl fmt::Display for Ordered {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("ordered diagnostic")
            }
        }
        impl Error for Ordered {}
        impl Drop for Ordered {
            fn drop(&mut self) {
                assert_eq!(self.1.load(Ordering::SeqCst), 0);
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn finish(
            _: &mut Ordered,
            _: &mut SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
            Ok(ControlFlow::Continue(()))
        }

        let original_drops = Shared::new(AtomicUsize::new(0));
        let custody_drops = Shared::new(AtomicUsize::new(0));
        let account = Provider(Shared::clone(&custody_drops));
        let mut failure = None;
        let prepared = SourceDiagnosticPreparation::<Ordered>::prepare_with(
            &SourceContext::charged(&account),
            finish,
            &mut failure,
            select,
            proceed,
        )
        .expect("diagnostic preparation");
        let mut cause = prepared.retain(Ordered(
            Shared::clone(&original_drops),
            Shared::clone(&custody_drops),
        ));
        assert!(cause.source().unwrap().is::<Ordered>());
        let mut calls = 0;
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| {
                calls += 1;
                Ok(ControlFlow::Break(()))
            }),
            Ok(ControlFlow::Break(()))
        ));
        assert_eq!(calls, 1);
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = cause.visit_diagnostics(&mut |_| panic!("visitor unwind"));
            }))
            .is_err()
        );
        assert_eq!(original_drops.load(Ordering::SeqCst), 0);
        assert_eq!(custody_drops.load(Ordering::SeqCst), 0);
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| Ok(ControlFlow::Continue(()))),
            Ok(ControlFlow::Continue(()))
        ));
        let outer_custody_drops = Shared::new(AtomicUsize::new(0));
        let outer_account = Provider(Shared::clone(&outer_custody_drops));
        let prepared = SourceDiagnosticPreparation::<Nested>::prepare_with(
            &SourceContext::charged(&outer_account),
            nested,
            &mut failure,
            select,
            proceed,
        )
        .expect("outer diagnostic preparation");
        let mut outer = prepared.retain(Nested(cause));
        let selected = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let mut visited = 0;
            assert!(matches!(
                outer.visit_diagnostics(&mut |_| {
                    visited += 1;
                    Ok(ControlFlow::Continue(()))
                }),
                Ok(ControlFlow::Continue(()))
            ));
            assert_eq!(visited, 2);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(selected, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        let mut visited = 0;
        assert!(matches!(
            outer.visit_diagnostics(&mut |_| {
                visited += 1;
                Ok(ControlFlow::Break(()))
            }),
            Ok(ControlFlow::Break(()))
        ));
        assert_eq!(visited, 1);
        let mut leases = Vec::new();
        assert!(matches!(
            outer.visit_diagnostics(&mut |lease| {
                leases.push(lease);
                Ok(ControlFlow::Continue(()))
            }),
            Ok(ControlFlow::Continue(()))
        ));
        assert_eq!(leases.len(), 2);
        drop(outer);
        assert_eq!(original_drops.load(Ordering::SeqCst), 0);
        assert_eq!(custody_drops.load(Ordering::SeqCst), 0);
        assert_eq!(outer_custody_drops.load(Ordering::SeqCst), 0);
        drop(leases);
        assert_eq!(original_drops.load(Ordering::SeqCst), 1);
        assert_eq!(custody_drops.load(Ordering::SeqCst), 1);
        assert_eq!(outer_custody_drops.load(Ordering::SeqCst), 1);

        let original_drops = Shared::new(AtomicUsize::new(0));
        let custody_drops = Shared::new(AtomicUsize::new(0));
        let account = Provider(Shared::clone(&custody_drops));
        let prepared = SourceDiagnosticPreparation::<Ordered>::prepare_with(
            &SourceContext::charged(&account),
            finish,
            &mut failure,
            select,
            proceed,
        )
        .expect("movable diagnostic preparation");
        let mut cause = prepared.retain(Ordered(
            Shared::clone(&original_drops),
            Shared::clone(&custody_drops),
        ));
        let mut lease = None;
        assert!(matches!(
            cause.visit_diagnostics(&mut |prepared| {
                lease = Some(prepared);
                Ok(ControlFlow::Continue(()))
            }),
            Ok(ControlFlow::Continue(()))
        ));
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| panic!("leased custody cannot be prepared twice")),
            Err(SourceDiagnosticFinalizationError::SharedOwner)
        ));
        drop(account);
        drop(cause);
        assert_eq!(original_drops.load(Ordering::SeqCst), 0);
        assert_eq!(custody_drops.load(Ordering::SeqCst), 0);
        std::thread::spawn(move || drop(lease)).join().unwrap();
        assert_eq!(original_drops.load(Ordering::SeqCst), 1);
        assert_eq!(custody_drops.load(Ordering::SeqCst), 1);
    }
}
