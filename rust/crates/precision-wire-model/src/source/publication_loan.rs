use std::{cell::Cell, fmt, marker::PhantomData, num::NonZeroUsize, rc::Rc};

use super::SourceContext;

#[derive(Clone, Copy)]
struct PublicationCredit {
    context: NonZeroUsize,
    bytes: u64,
}

thread_local! {
    static UNPUBLISHED_REPLY: Cell<Option<PublicationCredit>> = const { Cell::new(None) };
}

/// Restores the enclosing unused result slot after this member returns.
pub(crate) struct PublicationScope(Option<PublicationCredit>, PhantomData<Rc<()>>);

impl PublicationScope {
    pub(super) fn enter(
        context: &SourceContext<'_>,
        publishing: usize,
        member_reply: usize,
    ) -> Option<Self> {
        if !context.accepts_local_publication_loan() {
            return None;
        }
        Self::from_vacant_reply(context, publishing, member_reply)
    }

    /// Loans a character root's empty reply to visitation on the same source account.
    pub(crate) fn enter_nested_text(context: &SourceContext<'_>, vacant: usize) -> Option<Self> {
        if !context.supports_nested_local_scratch() {
            return None;
        }
        Self::from_vacant_reply(context, vacant, 0)
    }

    fn from_vacant_reply(
        context: &SourceContext<'_>,
        publishing: usize,
        member_reply: usize,
    ) -> Option<Self> {
        if publishing < member_reply + size_of::<Self>() {
            return None;
        }
        let ledgers = size_of::<Self>() + size_of::<Option<SourcePublicationLoan<'_>>>();
        let bytes = publishing.checked_sub(ledgers)?;
        if bytes == 0 {
            return None;
        }
        let credit = PublicationCredit {
            context: identity(context),
            bytes: u64::try_from(bytes).ok()?,
        };
        Some(Self(
            UNPUBLISHED_REPLY.with(|slot| slot.replace(Some(credit))),
            PhantomData,
        ))
    }
}

impl Drop for PublicationScope {
    fn drop(&mut self) {
        UNPUBLISHED_REPLY.with(|slot| slot.set(self.0));
    }
}

/// Exclusive workspace from a synchronous member's unpublished typed reply.
///
/// Only the source traversal can lend this portion of an already admitted
/// reply, and the provider receives it only during a local scratch operation.
#[doc(hidden)]
pub struct SourcePublicationLoan<'context> {
    credit: PublicationCredit,
    _context: PhantomData<(&'context (), Rc<()>)>,
}

impl<'context> SourcePublicationLoan<'context> {
    pub(super) fn take(context: &'context SourceContext<'_>) -> Option<Self> {
        UNPUBLISHED_REPLY.with(|slot| {
            let credit = slot
                .get()
                .filter(|credit| credit.context == identity(context))?;
            slot.set(None);
            Some(Self {
                credit,
                _context: PhantomData,
            })
        })
    }

    /// The portion of the original reply available for this operation.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.credit.bytes
    }
}

impl fmt::Debug for SourcePublicationLoan<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourcePublicationLoan")
            .field("bytes", &self.bytes())
            .finish()
    }
}

impl Drop for SourcePublicationLoan<'_> {
    fn drop(&mut self) {
        UNPUBLISHED_REPLY.with(|slot| slot.set(Some(self.credit)));
    }
}

#[expect(clippy::expect_used, reason = "a reference never has a null address")]
fn identity(context: &SourceContext<'_>) -> NonZeroUsize {
    NonZeroUsize::new(std::ptr::from_ref(context).addr()).expect("borrowed source context")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_loan_is_exclusive_and_restores_the_original_scope() {
        let context = SourceContext::refusing();
        let other = SourceContext::refusing();
        let credit = PublicationCredit {
            context: identity(&context),
            bytes: 48,
        };
        let prior = UNPUBLISHED_REPLY.with(|slot| slot.replace(Some(credit)));
        let scope = PublicationScope(prior, PhantomData);
        assert!(SourcePublicationLoan::take(&other).is_none());
        let loan = SourcePublicationLoan::take(&context).unwrap();
        assert_eq!(loan.bytes(), credit.bytes);
        assert!(SourcePublicationLoan::take(&context).is_none());
        drop(loan);
        assert!(SourcePublicationLoan::take(&context).is_some());
        drop(scope);
        assert!(SourcePublicationLoan::take(&context).is_none());
    }
}
