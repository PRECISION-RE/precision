use super::SourceContext;
use crate::BufferedConsumption;

/// Buffered descendant normalization under a specific original account and consumption contract.
#[derive(Debug)]
pub struct BufferedNormalization<'account> {
    context: SourceContext<'account>,
    consumption: BufferedConsumption,
    provider: *const (),
}

impl<'account> BufferedNormalization<'account> {
    pub(super) fn new<Provider: ?Sized>(
        context: SourceContext<'account>,
        consumption: BufferedConsumption,
        provider: &'account Provider,
    ) -> Self {
        Self {
            context,
            consumption,
            provider: std::ptr::from_ref(provider).cast(),
        }
    }

    pub(super) fn matches<Provider: ?Sized>(
        &self,
        context: &SourceContext<'_>,
        consumption: BufferedConsumption,
        provider: &Provider,
    ) -> bool {
        self.consumption_in(context, provider) == Some(consumption)
    }

    pub(super) fn consumption_in<Provider: ?Sized>(
        &self,
        context: &SourceContext<'_>,
        provider: &Provider,
    ) -> Option<BufferedConsumption> {
        (self.context.has_same_account(context) && self.owns_provider(provider))
            .then_some(self.consumption)
    }

    pub(super) fn forward<Original: ?Sized, Filtered: ?Sized>(
        self,
        original: &Original,
        filtered: &'account Filtered,
    ) -> Option<Self> {
        self.owns_provider(original)
            .then(|| Self::new(self.context, self.consumption, filtered))
    }

    fn owns_provider<Provider: ?Sized>(&self, provider: &Provider) -> bool {
        std::ptr::eq(self.provider, std::ptr::from_ref(provider).cast())
    }
}
