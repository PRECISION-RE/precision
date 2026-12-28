use std::ops::ControlFlow;
use std::sync::Mutex;

use crate::request_response_error::RequestResponseError;

/// What the request decoder offered: a response capacity, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedOffer(pub(crate) Option<u64>);

/// The single response offer supplied by the request decoder, absent until it is recorded.
#[derive(Default)]
pub(crate) struct RequestResponseOffer(Mutex<Option<DecodedOffer>>);

impl RequestResponseOffer {
    pub(crate) fn record(
        &self,
        offer: Option<u64>,
    ) -> Result<ControlFlow<()>, RequestResponseError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut recorded = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if recorded.is_some() {
            return Err(RequestResponseError::OfferAlreadyRecorded);
        }
        *recorded = Some(DecodedOffer(offer));
        Ok(ControlFlow::Continue(()))
    }

    pub(crate) fn get(&self) -> Option<DecodedOffer> {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn capacity(&self, server: u64) -> Option<u64> {
        self.get()
            .map(|offer| crate::response::effective_response_capacity(server, offer.0))
    }

    pub(crate) fn terminal_capacity(
        &self,
        server: u64,
    ) -> Result<Option<u64>, RequestResponseError> {
        let Some(DecodedOffer(client)) = self.get() else {
            return Ok(None);
        };
        let capacity = crate::response::effective_response_capacity(server, client);
        let required = crate::response::server_cancellation_length();
        if capacity < required {
            return Err(RequestResponseError::TerminalCapacity {
                capacity,
                required,
                server,
                client,
            });
        }
        Ok(Some(capacity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_the_decoder_offer_once_and_preserves_a_prior_stop() {
        for offer in [None, Some(0), Some(17)] {
            let recorded = RequestResponseOffer::default();
            assert!(matches!(
                recorded.record(offer),
                Ok(ControlFlow::Continue(()))
            ));
            assert_eq!(recorded.get(), Some(DecodedOffer(offer)));
            assert_eq!(
                recorded.capacity(10),
                Some(offer.map_or(10, |client| client.min(10)))
            );
            assert!(matches!(
                recorded.record(Some(1)),
                Err(RequestResponseError::OfferAlreadyRecorded)
            ));
            assert_eq!(recorded.get(), Some(DecodedOffer(offer)));
        }
        let recorded = RequestResponseOffer::default();
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                recorded.record(Some(17)),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(recorded.get(), None);
        assert_eq!(recorded.capacity(10), None);

        assert!(matches!(
            recorded.record(None),
            Ok(ControlFlow::Continue(()))
        ));
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                recorded.record(Some(17)),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(recorded.get(), Some(DecodedOffer(None)));
    }

    #[test]
    fn terminal_capacity_uses_the_exact_wire_minimum() {
        let required = crate::response::server_cancellation_length();
        for (server, offer, accepted) in [
            (required - 1, None, false),
            (required, None, true),
            (required + 1, Some(required - 1), false),
            (required + 1, Some(required), true),
        ] {
            let recorded = RequestResponseOffer::default();
            assert!(matches!(
                recorded.record(offer),
                Ok(ControlFlow::Continue(()))
            ));
            let outcome = recorded.terminal_capacity(server);
            assert_eq!(outcome.is_ok(), accepted);
            if !accepted {
                assert!(
                    matches!(outcome, Err(RequestResponseError::TerminalCapacity { capacity, required: actual, server: actual_server, client }) if capacity == required - 1 && actual == required && actual_server == server && client == offer)
                );
            }
        }
    }
}
