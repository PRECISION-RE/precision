/// Consults the cut-point hook of a project at a named point, returning the interruption as an error.
///
/// Without the `fault-injection` feature the macro expands to nothing, so a production build has no way to stop
/// a checkpoint at a cut point.
#[cfg(feature = "fault-injection")]
macro_rules! cut {
    ($project:expr, $point:expr) => {
        $project.cuts.reached($point).map_err(|interrupt| {
            $crate::error::ProjectError::Interrupted {
                point: interrupt.point().name().to_owned(),
            }
        })?
    };
}

#[cfg(not(feature = "fault-injection"))]
macro_rules! cut {
    ($project:expr, $point:expr) => {};
}
