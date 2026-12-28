//! Neutral scratch accounting for retained source state.
//!
//! A streamed validator that keeps state across the elements of a source reserves it through the pass context it
//! receives. The contract knows bytes only: the account that implements it owns admission, the typed causes of its
//! refusals and the arithmetic of count times element size. A model never sees the account and cannot release bytes
//! it did not reserve, because only this module constructs the release token.

use std::error::Error;
use std::fmt;

use super::SourcePublicationLoan;

/// Neutral refusal of a scratch reservation. The account records its typed cause where its pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScratchRefusal;

impl fmt::Display for ScratchRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("source scratch reservation refused")
    }
}

impl Error for ScratchRefusal {}

/// Release authority of a grant. Only this module constructs it, so no model releases bytes it did not reserve.
///
/// ```compile_fail
/// use precision_wire_model::ReleaseToken;
/// let _ = ReleaseToken { _sealed: () };
/// ```
#[derive(Debug)]
pub struct ReleaseToken {
    _sealed: (),
}

impl ReleaseToken {
    pub(super) const fn new() -> Self {
        Self { _sealed: () }
    }
}

/// The account of one charged pass: it reserves and releases the scratch bytes of retained source state.
pub trait ScratchAccount: fmt::Debug {
    /// Checks the owning source execution before the model continues local work.
    fn checkpoint(&self) -> std::ops::ControlFlow<()> {
        std::ops::ControlFlow::Continue(())
    }

    /// Checks the source execution at a known occurrence of the verified document.
    fn checkpoint_at(&self, _position: super::SourcePosition) -> std::ops::ControlFlow<()> {
        self.checkpoint()
    }

    /// Checks the original execution during reuse of a synchronous scratch frame.
    ///
    /// None keeps the individual-admission route. A provider that returns Some
    /// supports the checkpoint through the entire visitation.
    fn local_source_checkpoint(&self) -> Option<std::ops::ControlFlow<()>> {
        None
    }

    /// Reserves `count` elements of `element_size` bytes each.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when the account refuses the reservation; nothing is reserved then.
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<super::SourceScratchReceipt, ScratchRefusal>;

    /// Reserves a debit whose receipt may borrow the original account.
    ///
    /// # Errors
    /// The original account refused the reservation.
    fn reserve_scoped(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<super::ScopedSourceScratchReceipt<'_>, ScratchRefusal> {
        self.reserve(count, element_size).map(Into::into)
    }

    /// Guard storage the caller includes in a local scratch request.
    ///
    /// The default local frame retains a concrete `ScratchGrant`.
    /// A provider that charges its own guard in both local entry points
    /// can return zero here.
    fn local_scratch_guard_bytes(&self) -> usize {
        size_of::<ScratchGrant<'_, Self>>()
    }

    /// Whether a local continuation can make another synchronous admission.
    ///
    /// Providers that opt in must use the original scratch account for both
    /// frames and keep the enclosing frame live until the inner call returns.
    #[doc(hidden)]
    fn supports_nested_local_scratch(&self) -> bool {
        false
    }

    /// Holds local scratch for exactly one synchronous continuation.
    ///
    /// # Errors
    /// The original account refused the frame and did not run the continuation.
    fn with_local_scratch(
        &self,
        bytes: u64,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        let receipt = self.reserve_scoped(1, bytes)?;
        let _grant = ScratchGrant::new(self, 1, bytes, receipt);
        resume();
        Ok(())
    }

    /// Holds resident scratch and then enters a continuation with additional scratch.
    ///
    /// An account may reuse completed admission workspace for the continuation. The
    /// default keeps the full debit, and a refusal leaves the continuation uncalled.
    ///
    /// # Errors
    /// The original account refuses the requested workspace.
    fn with_local_scratch_phases(
        &self,
        resident: u64,
        after_admission: u64,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        self.with_local_scratch(
            resident
                .checked_add(after_admission)
                .ok_or(ScratchRefusal)?,
            resume,
        )
    }

    /// Whether this provider can account for a loan from its own indexed reply.
    #[doc(hidden)]
    fn accepts_local_publication_loan(&self) -> bool {
        false
    }

    /// Holds this operation's remaining scratch while a publication loan is live.
    ///
    /// # Errors
    /// The original account refused the remaining scratch.
    #[doc(hidden)]
    fn with_lent_local_scratch_phases(
        &self,
        resident: u64,
        after_admission: u64,
        _loan: &SourcePublicationLoan<'_>,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        self.with_local_scratch_phases(resident, after_admission, resume)
    }

    /// Whether prepared scratch can retire its initial phase before the continuation ends.
    fn can_retire_local_preparation(&self) -> bool {
        false
    }

    /// Whether an admitted local frame can cover a nested synchronous comparison.
    ///
    /// Opting in requires the same admission authority for both frames. Source
    /// checkpoints must remain callable while the outer frame is held.
    fn can_reuse_local_comparison(&self) -> bool {
        false
    }

    /// Whether one local frame may own a buffered acquisition and its model visit.
    /// Both scopes must use the same admission authority throughout delivery.
    /// The account can check the original source while that frame is live.
    fn can_share_local_acquisition(&self) -> bool {
        false
    }

    /// Holds an admitted preparation and delivery scope for one continuation.
    ///
    /// Providers that can release an exact part of the original grant may retire
    /// the declared preparation on request. Other providers keep it until return.
    ///
    /// # Errors
    /// The original provider refuses the scope.
    fn with_prepared_local_scratch(
        &self,
        bytes: u64,
        resume: &mut dyn FnMut(Option<&mut dyn LocalScratchFrame>),
    ) -> Result<(), ScratchRefusal> {
        self.with_local_scratch(bytes, &mut || resume(None))
    }

    /// Releases a raw reservation made by [`ScratchAccount::reserve`] with the same arguments.
    fn release(&self, token: ReleaseToken, count: u64, element_size: u64);

    /// Admits `count` retained entries of the streamed value under the account's entry budget.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when the account refuses the entries; nothing is admitted then.
    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal>;

    /// Prepares independent diagnostic custody when this account supports it.
    ///
    /// None leaves the raw provider's existing error contract unchanged.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when the provider refuses its own preparation.
    fn prepare_diagnostic(
        &self,
        _count: u64,
        _element_size: u64,
    ) -> Result<Option<super::SourceDiagnosticParts>, ScratchRefusal> {
        Ok(None)
    }

    /// Finalizes a provider-owned diagnostic when its output is final.
    /// TODO: Replace sequential adoption with original-provider prepared finality.
    ///
    /// False leaves the original live custody unchanged.
    ///
    /// # Errors
    /// Original provider or ownership refusal.
    fn finalize_diagnostic(
        &self,
        _owner: &mut (dyn std::any::Any + Send + Sync),
    ) -> Result<std::ops::ControlFlow<(), bool>, super::SourceDiagnosticFinalizationError> {
        Ok(std::ops::ControlFlow::Continue(false))
    }
}

/// A provider's locally admitted frame that can release its completed preparation.
pub trait LocalScratchFrame {
    /// Retires this amount from the original local reservation.
    fn retire_preparation(&mut self, bytes: u64);
}

/// One retirement of a preparation already covered by the original local frame.
pub struct LocalScratchPreparation<'frame> {
    frame: Option<&'frame mut dyn LocalScratchFrame>,
    bytes: u64,
}

impl fmt::Debug for LocalScratchPreparation<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalScratchPreparation")
            .finish_non_exhaustive()
    }
}

impl LocalScratchPreparation<'_> {
    pub(super) fn has_frame(&self) -> bool {
        self.frame.is_some()
    }

    /// Completes preparation while keeping live handoff bytes on the original frame.
    ///
    /// The retained bytes stay admitted for the rest of the local operation.
    ///
    /// # Errors
    /// The retained bytes exceed the admitted preparation.
    pub fn complete_retaining(self, retained: u64) -> Result<(), crate::ProjectionError> {
        let released = self
            .bytes
            .checked_sub(retained)
            .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)?;
        if released != 0
            && let Some(frame) = self.frame
        {
            frame.retire_preparation(released);
        }
        Ok(())
    }

    /// Marks the preparation as consumed before delivery.
    pub fn complete(self) {
        if let Some(frame) = self.frame {
            frame.retire_preparation(self.bytes);
        }
    }
}

/// A reservation of scratch bytes, released when it drops. Only [`SourceContext::reserve`] creates one.
#[derive(Debug)]
pub struct ScratchGrant<'account, Account: ScratchAccount + ?Sized = dyn ScratchAccount + 'account>
{
    account: &'account Account,
    receipt: super::ScopedSourceScratchReceipt<'account>,
}

impl<'account, Account: ScratchAccount + ?Sized> ScratchGrant<'account, Account> {
    fn new(
        account: &'account Account,
        count: u64,
        element_size: u64,
        mut receipt: super::ScopedSourceScratchReceipt<'account>,
    ) -> Self {
        receipt.bind_raw(count, element_size);
        Self { account, receipt }
    }
}

impl<Account: ScratchAccount + ?Sized> Drop for ScratchGrant<'_, Account> {
    fn drop(&mut self) {
        if let Some((count, element_size)) = self.receipt.raw_debit() {
            self.account
                .release(ReleaseToken::new(), count, element_size);
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Scratch<'account> {
    Refusing,
    Charged(&'account dyn ScratchAccount),
}

/// The pass context a source entrance receives: every retained-state reservation goes through it.
///
/// The refusing context is the one for callers outside a charged pass; it refuses every reservation.
#[derive(Debug, Clone, Copy)]
pub struct SourceContext<'account> {
    scratch: Scratch<'account>,
}

impl<'account> SourceContext<'account> {
    pub(super) fn has_same_account(&self, other: &SourceContext<'_>) -> bool {
        match (self.scratch, other.scratch) {
            (Scratch::Charged(left), Scratch::Charged(right)) => std::ptr::eq(left, right),
            _ => false,
        }
    }

    pub(super) fn owns_grant(&self, grant: &ScratchGrant<'_>) -> bool {
        let authority = SourceContext::charged(grant.account);
        self.has_same_account(&authority)
    }

    /// Context of a caller outside a charged pass: every reservation is refused.
    #[must_use]
    pub const fn refusing() -> Self {
        Self {
            scratch: Scratch::Refusing,
        }
    }

    /// Context of one charged pass, whose reservations the account admits.
    #[must_use]
    pub const fn charged(account: &'account dyn ScratchAccount) -> Self {
        Self {
            scratch: Scratch::Charged(account),
        }
    }

    /// Checks the original source operation without admitting entries or changing reserved memory.
    ///
    /// # Errors
    /// The original pending projection fault.
    pub fn checkpoint(&self) -> Result<std::ops::ControlFlow<()>, crate::ProjectionError> {
        self.checkpoint_with(|account| account.checkpoint())
    }

    /// Checks the original source operation at the selected occurrence.
    ///
    /// # Errors
    /// The original pending projection fault.
    pub fn checkpoint_at(
        &self,
        position: super::SourcePosition,
    ) -> Result<std::ops::ControlFlow<()>, crate::ProjectionError> {
        self.checkpoint_with(|account| account.checkpoint_at(position))
    }

    fn checkpoint_with(
        &self,
        check: impl FnOnce(&dyn ScratchAccount) -> std::ops::ControlFlow<()>,
    ) -> Result<std::ops::ControlFlow<()>, crate::ProjectionError> {
        use std::ops::ControlFlow;

        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let observed = match self.scratch {
            Scratch::Refusing => ControlFlow::Continue(()),
            Scratch::Charged(account) => check(account),
        };
        match crate::projection_checkpoint()? {
            ControlFlow::Continue(()) => Ok(observed),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    /// Checks the original account's supported synchronous source stop.
    ///
    /// `None` means the account requires the owned protocol for source delivery.
    ///
    /// # Errors
    /// The original pending projection fault.
    pub fn local_source_checkpoint(
        &self,
    ) -> Result<Option<std::ops::ControlFlow<()>>, crate::ProjectionError> {
        use std::ops::ControlFlow;

        if crate::projection_checkpoint()?.is_break() {
            return Ok(Some(ControlFlow::Break(())));
        }
        let Scratch::Charged(account) = self.scratch else {
            return Ok(None);
        };
        let checked = account.local_source_checkpoint();
        match crate::projection_checkpoint()? {
            ControlFlow::Continue(()) => Ok(checked),
            ControlFlow::Break(()) => Ok(Some(ControlFlow::Break(()))),
        }
    }

    pub(crate) fn require_local_source_checkpoint(
        &self,
    ) -> Result<std::ops::ControlFlow<()>, crate::ProjectionError> {
        self.local_source_checkpoint()?
            .ok_or(crate::ProjectionError::MissingScratchCheckpoint)
    }

    /// Checks the original account before each scalar of a known borrowed string.
    ///
    /// # Errors
    /// Original admission, checkpoint or projection refusal.
    pub fn check_borrowed_text(
        &self,
        text: &str,
    ) -> Result<crate::Projection, crate::ProjectionError> {
        crate::traversal::visitation_protocol::check_borrowed_text(self, text)
    }

    /// Storage the caller includes when its account retains a local guard.
    #[doc(hidden)]
    #[must_use]
    pub fn local_scratch_guard_bytes(&self) -> usize {
        match self.scratch {
            Scratch::Refusing => 0,
            Scratch::Charged(account) => account.local_scratch_guard_bytes(),
        }
    }

    pub(crate) fn supports_nested_local_scratch(&self) -> bool {
        match self.scratch {
            Scratch::Refusing => false,
            Scratch::Charged(account) => account.supports_nested_local_scratch(),
        }
    }

    pub(super) fn accepts_local_publication_loan(&self) -> bool {
        match self.scratch {
            Scratch::Refusing => false,
            Scratch::Charged(account) => account.accepts_local_publication_loan(),
        }
    }

    pub(super) fn can_retire_local_preparation(&self) -> bool {
        match self.scratch {
            Scratch::Refusing => false,
            Scratch::Charged(account) => account.can_retire_local_preparation(),
        }
    }

    pub(super) fn can_reuse_local_comparison(&self) -> bool {
        match self.scratch {
            Scratch::Refusing => false,
            Scratch::Charged(account) => account.can_reuse_local_comparison(),
        }
    }

    pub(super) fn can_share_local_acquisition(&self) -> bool {
        match self.scratch {
            Scratch::Refusing => false,
            Scratch::Charged(account) => account.can_share_local_acquisition(),
        }
    }

    /// Reserves `count` elements of `element_size` bytes of retained state.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when this context refuses, or its account refuses the reservation.
    pub fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<ScratchGrant<'account>, ScratchRefusal> {
        match self.scratch {
            Scratch::Refusing => Err(ScratchRefusal),
            Scratch::Charged(account) => {
                let receipt = account.reserve_scoped(count, element_size)?;
                Ok(ScratchGrant::new(account, count, element_size, receipt))
            }
        }
    }

    /// Admits scratch for a local consumer without transferring source authority.
    ///
    /// # Errors
    /// The original account refused the reservation.
    pub(crate) fn reserve_scoped(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<super::ScopedSourceScratchReceipt<'account>, ScratchRefusal> {
        let Scratch::Charged(account) = self.scratch else {
            return Err(ScratchRefusal);
        };
        let mut receipt = account.reserve_scoped(count, element_size)?;
        receipt.bind_account(account, count, element_size);
        Ok(receipt)
    }

    /// Admits synchronous local scratch under this context's original account.
    ///
    /// The caller owns the operation and receiving storage and selects its typed failure
    /// inside the continuation before releasing local scratch.
    ///
    /// # Errors
    /// Original admission, continuation failure or callback protocol refusal.
    pub fn with_local_scratch<T, E>(
        &self,
        bytes: u64,
        operation: impl FnOnce() -> Result<T, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
    ) -> Result<std::ops::ControlFlow<(), T>, E> {
        self.with_prepared_local_scratch(bytes, 0, move |_| operation(), projection)
    }

    /// Runs a preparation and delivery under one original admission.
    ///
    /// The caller includes the preparation only for state it consumes before
    /// requesting retirement. The callback may request retirement after its final
    /// use of that state and immediately checks the original operation again.
    ///
    /// # Errors
    /// Original admission, continuation failure or callback protocol refusal.
    pub fn with_prepared_local_scratch<T, E>(
        &self,
        resident: u64,
        preparation: u64,
        operation: impl FnOnce(LocalScratchPreparation<'_>) -> Result<T, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
    ) -> Result<std::ops::ControlFlow<(), T>, E> {
        self.with_local_scratch_inner::<_, _, false>(
            resident,
            preparation,
            0,
            operation,
            projection,
        )
    }

    /// Admits preparation state and lends the original provider's completed
    /// admission workspace to the synchronous operation.
    ///
    /// # Errors
    /// Original admission, operation, or continuation protocol refusal.
    #[doc(hidden)]
    pub fn with_local_scratch_phases<T, E>(
        &self,
        resident: u64,
        after_admission: u64,
        operation: impl FnOnce() -> Result<T, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
    ) -> Result<std::ops::ControlFlow<(), T>, E> {
        self.with_local_scratch_inner::<_, _, false>(
            resident,
            0,
            after_admission,
            move |_| operation(),
            projection,
        )
    }

    pub(crate) fn with_local_text_scratch_phases<T, E>(
        &self,
        resident: u64,
        after_admission: u64,
        operation: impl FnOnce() -> Result<T, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
    ) -> Result<std::ops::ControlFlow<(), T>, E> {
        self.with_local_scratch_inner::<_, _, true>(
            resident,
            0,
            after_admission,
            move |_| operation(),
            projection,
        )
    }

    fn with_local_scratch_inner<T, E, const LEND_PUBLICATION: bool>(
        &self,
        resident: u64,
        preparation: u64,
        after_admission: u64,
        operation: impl FnOnce(LocalScratchPreparation<'_>) -> Result<T, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
    ) -> Result<std::ops::ControlFlow<(), T>, E> {
        use std::ops::ControlFlow;

        if crate::projection_checkpoint()
            .map_err(&projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let Scratch::Charged(account) = self.scratch else {
            return Err(projection(crate::traversal::root_scope::record_fault(
                ScratchRefusal.into(),
            )));
        };
        let phase = if preparation == 0 {
            0
        } else {
            crate::checked_workspace_size(preparation, &[size_of::<LocalScratchPreparation<'_>>()])
                .map_err(|source| projection(crate::traversal::root_scope::record_fault(source)))?
        };
        let bytes = resident
            .checked_add(phase)
            .filter(|bytes| bytes.checked_add(after_admission).is_some())
            .ok_or_else(|| {
                projection(crate::traversal::root_scope::record_fault(
                    crate::ProjectionError::WorkspaceSizeOverflow,
                ))
            })?;
        let mut operation = Some(operation);
        let mut outcome = None;
        let mut repeated = false;
        let mut resume = |frame: Option<&mut dyn LocalScratchFrame>| {
            let Some(operation) = operation.take() else {
                repeated = true;
                return;
            };
            if matches!(
                crate::projection_checkpoint(),
                Ok(ControlFlow::Continue(()))
            ) {
                outcome = Some(operation(LocalScratchPreparation {
                    frame,
                    bytes: phase,
                }));
            }
        };
        let admitted = if LEND_PUBLICATION && let Some(loan) = SourcePublicationLoan::take(self) {
            account
                .with_lent_local_scratch_phases(bytes, after_admission, &loan, &mut || resume(None))
        } else if after_admission != 0 {
            account.with_local_scratch_phases(bytes, after_admission, &mut || resume(None))
        } else if preparation == 0 {
            account.with_local_scratch(bytes, &mut || resume(None))
        } else {
            account.with_prepared_local_scratch(bytes, &mut resume)
        };
        let outcome = outcome.transpose()?;
        if crate::projection_checkpoint()
            .map_err(&projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if repeated {
            return Err(projection(crate::traversal::root_scope::record_fault(
                crate::ProjectionError::RepeatedScratchContinuation,
            )));
        }
        if let Some(outcome) = outcome {
            return Ok(ControlFlow::Continue(outcome));
        }
        admitted.map_err(|source| {
            projection(crate::traversal::root_scope::record_fault(source.into()))
        })?;
        Err(projection(crate::traversal::root_scope::record_fault(
            crate::ProjectionError::MissingScratchContinuation,
        )))
    }

    /// Prepares provider-owned diagnostic custody when available.
    ///
    /// A returned owner conveys no independent admission certificate.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when the account refuses its own preparation.
    pub fn prepare_diagnostic(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<Option<super::SourceDiagnosticCustody>, ScratchRefusal> {
        match self.scratch {
            Scratch::Refusing => Ok(None),
            Scratch::Charged(account) => account
                .prepare_diagnostic(count, element_size)
                .map(|parts| parts.map(super::SourceDiagnosticCustody::new)),
        }
    }

    /// Finalizes a diagnostic through this context's original provider.
    /// TODO: Replace sequential adoption with original-provider prepared finality.
    ///
    /// The caller establishes output finality before this operation.
    /// False keeps the original live custody unchanged.
    ///
    /// # Errors
    /// Original provider or ownership refusal.
    pub fn finalize_diagnostic(
        &self,
        custody: &mut super::SourceDiagnosticCustody,
    ) -> Result<std::ops::ControlFlow<(), bool>, super::SourceDiagnosticFinalizationError> {
        if crate::projection_checkpoint()
            .map_err(super::SourceDiagnosticFinalizationError::Projection)?
            .is_break()
        {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let outcome = match self.scratch {
            Scratch::Refusing => Ok(std::ops::ControlFlow::Continue(false)),
            Scratch::Charged(account) => account.finalize_diagnostic(custody.owner_mut()?),
        };
        match outcome {
            Err(source) => Err(source),
            Ok(flow) => match crate::projection_checkpoint()
                .map_err(super::SourceDiagnosticFinalizationError::Projection)?
            {
                std::ops::ControlFlow::Continue(()) => Ok(flow),
                std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
            },
        }
    }

    /// Admits `count` retained entries under this context's policy; a refusing context admits none but an empty set.
    ///
    /// # Errors
    /// [`ScratchRefusal`] when this context refuses a non-empty admission, or its account refuses it.
    pub fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        match self.scratch {
            Scratch::Refusing if count == 0 => Ok(()),
            Scratch::Refusing => Err(ScratchRefusal),
            Scratch::Charged(account) => account.admit_entries(count),
        }
    }
}

/// Pushes one element into a vector whose capacity the pass charges.
///
/// The grown capacity is reserved before the vector grows, and the grant for the previous capacity is replaced, and
/// so released, only after that growth. The peak therefore holds both capacities; the retained total holds the new one.
///
/// # Errors
/// [`ScratchRefusal`] when the pass refuses the grown capacity; the vector and its grant are unchanged then.
pub fn push_charged<'account, T>(
    context: &SourceContext<'account>,
    values: &mut Vec<T>,
    grant: &mut Option<ScratchGrant<'account>>,
    value: T,
) -> Result<(), ScratchRefusal> {
    if values.len() == values.capacity() {
        let next = grown_capacity(values.capacity());
        let count = u64::try_from(next).unwrap_or(u64::MAX);
        let element_size = u64::try_from(std::mem::size_of::<T>()).unwrap_or(u64::MAX);
        let charged = context.reserve(count, element_size)?;
        values.reserve_exact(next - values.len());
        *grant = Some(charged);
    }
    values.push(value);
    Ok(())
}

/// The next capacity of a charged vector: four elements first, then doubling.
fn grown_capacity(capacity: usize) -> usize {
    if capacity == 0 {
        4
    } else {
        capacity.saturating_mul(2)
    }
}

#[cfg(test)]
mod tests {
    use super::{ScratchRefusal, SourceContext};
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    fn local_scratch_releases_the_original_raw_reservation_after_the_callback() {
        let account = LimitedScratchAccount::new(16);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 3).unwrap();
        let result = context.with_local_scratch(
            7,
            || {
                assert_eq!(account.retained(), 10);
                Ok(31)
            },
            std::convert::identity,
        );
        assert_eq!(result, Ok(std::ops::ControlFlow::Continue(31)));
        assert_eq!(account.retained(), 3);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn a_raw_account_still_retires_the_whole_original_prepared_reservation() {
        let account = LimitedScratchAccount::new(128);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 3).unwrap();
        let scope = 7 + 5 + size_of::<super::LocalScratchPreparation<'_>>() as u64;

        let result = context.with_prepared_local_scratch(
            7,
            5,
            |prepared| {
                assert_eq!(account.retained(), 3 + scope);
                prepared.complete();
                assert_eq!(account.retained(), 3 + scope);
                Ok(31)
            },
            std::convert::identity,
        );

        assert_eq!(result, Ok(std::ops::ControlFlow::Continue(31)));
        assert_eq!(account.retained(), 3);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn local_scratch_requires_exactly_one_resume_and_preserves_the_first_typed_cause() {
        use crate::{ProjectionError, ReleaseToken, ScratchAccount, SourceScratchReceipt};
        use std::cell::Cell;

        #[derive(Debug)]
        struct LocalProvider(usize);
        impl ScratchAccount for LocalProvider {
            fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
                panic!("the provider offers independent local admission")
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                panic!("the provider did not issue a raw receipt")
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
            fn with_local_scratch(
                &self,
                _: u64,
                resume: &mut dyn FnMut(),
            ) -> Result<(), ScratchRefusal> {
                for _ in 0..self.0 {
                    resume();
                }
                Ok(())
            }
        }

        let calls = Cell::new(0);
        let absent = SourceContext::charged(&LocalProvider(0)).with_local_scratch(
            1,
            || {
                calls.set(calls.get() + 1);
                Ok(())
            },
            std::convert::identity,
        );
        assert_eq!(absent, Err(ProjectionError::MissingScratchContinuation));
        assert_eq!(calls.get(), 0);
        let repeated = SourceContext::charged(&LocalProvider(2)).with_local_scratch(
            1,
            || {
                calls.set(calls.get() + 1);
                Ok(())
            },
            std::convert::identity,
        );
        assert_eq!(repeated, Err(ProjectionError::RepeatedScratchContinuation));
        assert_eq!(calls.get(), 1);
        let first = SourceContext::charged(&LocalProvider(2)).with_local_scratch(
            1,
            || {
                calls.set(calls.get() + 1);
                Err::<(), _>(ProjectionError::ProducerStopped)
            },
            std::convert::identity,
        );
        assert_eq!(first, Err(ProjectionError::ProducerStopped));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn the_refusing_context_refuses_every_reservation() {
        assert_eq!(
            SourceContext::refusing().reserve(1, 8).unwrap_err(),
            ScratchRefusal
        );
    }

    #[test]
    fn raw_accounts_without_diagnostic_custody_keep_their_existing_contract() {
        let account = LimitedScratchAccount::new(64);
        assert!(
            SourceContext::refusing()
                .prepare_diagnostic(1, 8)
                .unwrap()
                .is_none()
        );
        assert!(
            SourceContext::charged(&account)
                .prepare_diagnostic(1, 8)
                .unwrap()
                .is_none()
        );
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn provider_owned_diagnostic_outlives_its_borrowed_account() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use unsize::{CoerceUnsize, Coercion};

        #[derive(Debug)]
        struct Marker(Arc<AtomicUsize>);
        impl Drop for Marker {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        #[derive(Debug)]
        struct Provider(Arc<AtomicUsize>);
        impl super::ScratchAccount for Provider {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: super::ReleaseToken, _: u64, _: u64) {}
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
            fn prepare_diagnostic(
                &self,
                _: u64,
                _: u64,
            ) -> Result<Option<super::super::SourceDiagnosticParts>, ScratchRefusal> {
                fn retire(owner: triomphe::Arc<dyn std::any::Any + Send + Sync>) {
                    drop(owner);
                }
                let owner = triomphe::Arc::new(Marker(Arc::clone(&self.0)))
                    .unsize(Coercion!(to dyn std::any::Any + Send + Sync));
                Ok(Some((owner, retire)))
            }
        }

        let drops = Arc::new(AtomicUsize::new(0));
        let custody = {
            let account = Provider(Arc::clone(&drops));
            SourceContext::charged(&account)
                .prepare_diagnostic(1, 1)
                .unwrap()
                .unwrap()
        };
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(custody);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_grant_reserves_its_bytes_and_releases_them_once_on_drop() {
        let account = LimitedScratchAccount::new(64);
        let context = SourceContext::charged(&account);
        {
            let _grant = context.reserve(4, 8).unwrap();
            assert_eq!(account.retained(), 32);
            assert_eq!(account.releases(), 0);
        }
        assert_eq!(account.retained(), 0);
        assert_eq!(account.releases(), 1);
        let scoped = context.reserve_scoped(3, 5).unwrap();
        assert_eq!(account.retained(), 15);
        drop(scoped);
        assert_eq!(account.retained(), 0);
        assert_eq!(account.releases(), 2);
    }

    #[test]
    fn owned_grants_retire_their_own_receipts_without_raw_release() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use unsize::{CoerceUnsize, Coercion};

        #[derive(Debug)]
        struct Marker(Arc<AtomicUsize>);
        impl Drop for Marker {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        #[derive(Debug)]
        struct Provider(Arc<AtomicUsize>);
        impl super::ScratchAccount for Provider {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                fn retire(owner: triomphe::Arc<dyn std::any::Any + Send + Sync>) {
                    drop(owner);
                }
                let owner = triomphe::Arc::new(Marker(Arc::clone(&self.0)))
                    .unsize(Coercion!(to dyn std::any::Any + Send + Sync));
                Ok(crate::SourceScratchReceipt::owned(owner, retire))
            }
            fn release(&self, _: super::ReleaseToken, _: u64, _: u64) {
                panic!("owned grants do not use raw release");
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let retired = Arc::new(AtomicUsize::new(0));
        let account = Provider(Arc::clone(&retired));
        let context = SourceContext::charged(&account);
        let first = context.reserve(1, 8).unwrap();
        let second = context.reserve(1, 8).unwrap();
        drop(second);
        assert_eq!(retired.load(Ordering::SeqCst), 1);
        drop(first);
        assert_eq!(retired.load(Ordering::SeqCst), 2);
        let scoped = context.reserve_scoped(1, 8).unwrap();
        assert_eq!(retired.load(Ordering::SeqCst), 2);
        drop(scoped);
        assert_eq!(retired.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_refused_reservation_neither_grants_nor_releases() {
        let account = LimitedScratchAccount::new(16);
        let context = SourceContext::charged(&account);
        assert!(context.reserve(3, 8).is_err());
        assert_eq!(account.retained(), 0);
        assert_eq!(account.releases(), 0);
    }

    #[test]
    fn a_count_whose_product_overflows_is_refused_by_the_account() {
        let account = LimitedScratchAccount::new(u64::MAX);
        assert!(
            SourceContext::charged(&account)
                .reserve(u64::MAX, 2)
                .is_err()
        );
    }
}
