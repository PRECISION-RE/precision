/// Consults the cut-point hook of a journal at a named point, returning the interruption as an error.
///
/// Without the `fault-injection` feature the macro expands to nothing, so a production build has no way to stop
/// a run at a cut point.
#[cfg(feature = "fault-injection")]
macro_rules! cut {
    ($journal:expr, $point:expr) => {
        $journal
            .cuts
            .reached($point)
            .map_err($crate::error::JournalError::Cut)?
    };
}

#[cfg(not(feature = "fault-injection"))]
macro_rules! cut {
    ($journal:expr, $point:expr) => {};
}
