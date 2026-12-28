use std::fmt;
use std::io::{self, Write};

use super::{ReserveError, ReservedFillError};

/// Borrowed reservation with exact accepted-byte counting and sticky overrun refusal.
pub struct ReservedFill<'a> {
    remaining: &'a mut [u8],
    expected: usize,
    overrun: Option<usize>,
}

impl fmt::Debug for ReservedFill<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReservedFill")
            .field("expected", &self.expected)
            .field("written", &(self.expected - self.remaining.len()))
            .field("overrun", &self.overrun)
            .finish()
    }
}

impl<'a> ReservedFill<'a> {
    /// Emits directly into the supplied exact reservation.
    #[must_use]
    pub const fn new(target: &'a mut [u8]) -> Self {
        Self {
            expected: target.len(),
            remaining: target,
            overrun: None,
        }
    }

    /// Checks complete emission, retaining a refused overrun even after later writes.
    ///
    /// # Errors
    /// [`ReservedFillError`] for short emission or the first oversized write.
    pub fn finish(self) -> Result<(), ReservedFillError> {
        let written = self.expected - self.remaining.len();
        if let Some(additional) = self.overrun {
            return Err(ReservedFillError::Long {
                expected: self.expected,
                written,
                additional,
            });
        }
        if !self.remaining.is_empty() {
            return Err(ReservedFillError::Short {
                expected: self.expected,
                written,
            });
        }
        Ok(())
    }

    /// Settles the emitter's outcome against the exact-fill check.
    ///
    /// An overrun is reported first, since it is the cause that refuses the emitter's next write; the emitter's
    /// own failure comes before a short emission, which the emitter's failure usually causes.
    ///
    /// # Errors
    /// [`ReserveError::Fill`] for an overrun or a short emission, [`ReserveError::Emitter`] for the emitter's
    /// own failure.
    /// A stopped emission remains stopped even when it has not filled the reservation.
    pub fn settle<E: std::error::Error + 'static>(
        self,
        emitted: Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, ReserveError<E>> {
        match (self.finish(), emitted) {
            (Err(overrun @ ReservedFillError::Long { .. }), _) => Err(ReserveError::Fill(overrun)),
            (_, Err(source)) => Err(ReserveError::Emitter(source)),
            (_, Ok(std::ops::ControlFlow::Break(()))) => Ok(std::ops::ControlFlow::Break(())),
            (fill, Ok(std::ops::ControlFlow::Continue(()))) => fill
                .map(|()| std::ops::ControlFlow::Continue(()))
                .map_err(ReserveError::Fill),
        }
    }
}

impl Write for ReservedFill<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.overrun.is_some() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        if bytes.len() > self.remaining.len() {
            self.overrun = Some(bytes.len());
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.remaining.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_segmented_exact_emission_fill_only_the_borrowed_destination() {
        let mut empty = [];
        let mut fill = ReservedFill::new(&mut empty);
        fill.write_all(b"").unwrap();
        fill.flush().unwrap();
        assert_eq!(fill.finish(), Ok(()));
        let mut target = [0; 5];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"ab").unwrap();
        fill.write_all(b"cde").unwrap();
        assert_eq!(fill.finish(), Ok(()));
        assert_eq!(&target, b"abcde");
    }

    #[test]
    fn short_emission_preserves_exact_expected_and_accepted_lengths() {
        let mut target = [0; 5];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"ab").unwrap();
        assert_eq!(
            fill.finish(),
            Err(ReservedFillError::Short {
                expected: 5,
                written: 2
            })
        );
        assert_eq!(&target, b"ab\0\0\0");
    }

    #[test]
    fn ignored_overruns_remain_refused_and_never_partially_copy_the_write() {
        let mut target = [0; 5];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"ab").unwrap();
        assert_eq!(
            fill.write(b"cdef").unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        assert_eq!(
            fill.write(b"cde").unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        assert_eq!(
            fill.finish(),
            Err(ReservedFillError::Long {
                expected: 5,
                written: 2,
                additional: 4,
            })
        );
        assert_eq!(&target, b"ab\0\0\0");
    }

    #[test]
    fn an_overrun_after_exact_fill_is_still_an_error() {
        let mut target = [0; 1];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"a").unwrap();
        assert!(fill.write_all(b"b").is_err());
        assert_eq!(
            fill.finish(),
            Err(ReservedFillError::Long {
                expected: 1,
                written: 1,
                additional: 1,
            })
        );
        assert_eq!(&target, b"a");
    }

    #[derive(Debug, PartialEq)]
    struct EmitterRefusal;

    impl fmt::Display for EmitterRefusal {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("refused")
        }
    }

    impl std::error::Error for EmitterRefusal {}

    #[test]
    fn settle_reports_an_overrun_before_the_emitters_own_failure() {
        let mut target = [0; 1];
        let mut fill = ReservedFill::new(&mut target);
        let emitted = fill
            .write_all(b"ab")
            .map(|()| std::ops::ControlFlow::Continue(()))
            .map_err(|_| EmitterRefusal);
        assert!(matches!(
            fill.settle(emitted),
            Err(ReserveError::Fill(ReservedFillError::Long { .. }))
        ));
    }

    #[test]
    fn settle_reports_the_emitters_failure_before_a_short_emission() {
        let mut target = [0; 3];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"a").unwrap();
        assert!(matches!(
            fill.settle(Err::<std::ops::ControlFlow<()>, _>(EmitterRefusal)),
            Err(ReserveError::Emitter(EmitterRefusal))
        ));
    }

    #[test]
    fn settle_reports_a_short_emission_when_the_emitter_completed() {
        let mut target = [0; 3];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"a").unwrap();
        assert!(matches!(
            fill.settle(Ok::<_, EmitterRefusal>(std::ops::ControlFlow::Continue(()))),
            Err(ReserveError::Fill(ReservedFillError::Short {
                expected: 3,
                written: 1
            }))
        ));
    }

    #[test]
    fn stopped_emission_is_not_reclassified_as_a_short_fill() {
        let mut target = [0; 3];
        let mut fill = ReservedFill::new(&mut target);
        fill.write_all(b"a").unwrap();
        assert!(matches!(
            fill.settle(Ok::<_, EmitterRefusal>(std::ops::ControlFlow::Break(()))),
            Ok(std::ops::ControlFlow::Break(()))
        ));
    }
}
