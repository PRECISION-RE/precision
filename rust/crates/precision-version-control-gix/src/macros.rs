/// Consults the cut-point hook of a connector at a named point, returning the interruption as an error.
///
/// Without the `fault-injection` feature the macro expands to nothing, so a production build has no way to stop
/// a checkpoint at a cut point.
#[cfg(feature = "fault-injection")]
macro_rules! cut {
    ($connector:expr, $point:expr) => {
        $connector.cuts.reached($point).map_err(|interrupt| {
            precision_version_control::VersionControlError::Interrupted {
                point: interrupt.point().name().to_owned(),
            }
        })?
    };
}

#[cfg(not(feature = "fault-injection"))]
macro_rules! cut {
    ($connector:expr, $point:expr) => {};
}
