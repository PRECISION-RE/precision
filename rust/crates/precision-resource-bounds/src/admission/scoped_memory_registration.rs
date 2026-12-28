use super::LiveMemoryReservation;

mod sealed {
    pub trait Storage {}
    impl Storage for () {}
    impl Storage for Option<super::LiveMemoryReservation> {}
}

/// Registration storage for scratch tied to one admission provider.
///
/// Use `()` for a provider that only checks numeric limits and does not adopt
/// live reservations. Cumulative providers use `Option<LiveMemoryReservation>`.
pub trait ScopedMemoryRegistration: sealed::Storage + Default + std::fmt::Debug {
    #[doc(hidden)]
    fn slot_mut(&mut self) -> Option<&mut Option<LiveMemoryReservation>>;

    #[doc(hidden)]
    fn live(&self) -> Option<&LiveMemoryReservation>;
}

impl ScopedMemoryRegistration for () {
    fn slot_mut(&mut self) -> Option<&mut Option<LiveMemoryReservation>> {
        None
    }
    fn live(&self) -> Option<&LiveMemoryReservation> {
        None
    }
}

impl ScopedMemoryRegistration for Option<LiveMemoryReservation> {
    fn slot_mut(&mut self) -> Option<&mut Option<LiveMemoryReservation>> {
        Some(self)
    }
    fn live(&self) -> Option<&LiveMemoryReservation> {
        self.as_ref()
    }
}
