use super::{TypedFailureBoundaryError, TypedFailureCapture};

/// Runs one source operation with a nonescaping typed-stop capability.
///
/// ```compile_fail,E0521
/// use precision_wire_model::with_typed_failure_scope;
/// let mut escaped = None;
/// let _ = with_typed_failure_scope(|capture| {
///     escaped = Some(capture);
///     Ok::<_, std::io::Error>(())
/// });
/// ```
///
/// ```compile_fail,E0277
/// use precision_wire_model::with_typed_failure_scope;
/// let _ = with_typed_failure_scope(|capture| {
///     std::thread::scope(|scope| scope.spawn(|| { let _ = capture.capture(); }));
///     Ok::<_, std::io::Error>(())
/// });
/// ```
///
/// # Errors
/// The original operation failure or a claimed stop without a failure.
pub fn with_typed_failure_scope<T, E: std::error::Error + 'static>(
    operation: impl for<'scope> FnOnce(&'scope TypedFailureCapture) -> Result<T, E>,
) -> Result<T, TypedFailureBoundaryError<E>> {
    let capture = TypedFailureCapture::new();
    let output = operation(&capture);
    finish_typed_failure(&capture, output)
}

/// Runs an explicit state through one noncapturing typed-failure operation.
///
/// # Errors
/// The original operation failure or a claimed stop without a failure.
pub fn with_typed_failure_state<State, T, E: std::error::Error + 'static>(
    state: State,
    operation: for<'scope> fn(&'scope TypedFailureCapture, State) -> Result<T, E>,
) -> Result<T, TypedFailureBoundaryError<E>> {
    let capture = TypedFailureCapture::new();
    let output = operation(&capture, state);
    finish_typed_failure(&capture, output)
}

fn finish_typed_failure<T, E: std::error::Error + 'static>(
    capture: &TypedFailureCapture,
    output: Result<T, E>,
) -> Result<T, TypedFailureBoundaryError<E>> {
    match output {
        Err(source) => Err(TypedFailureBoundaryError::Operation(source)),
        Ok(_) if capture.0.borrow().owns_stop => Err(TypedFailureBoundaryError::Unreported),
        Ok(value) => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, ops::ControlFlow};

    use super::*;

    struct State<'a>(&'a Cell<bool>);

    impl Drop for State<'_> {
        fn drop(&mut self) {
            self.0.set(matches!(
                crate::projection_checkpoint(),
                Ok(ControlFlow::Break(()))
            ));
        }
    }

    fn fail(capture: &TypedFailureCapture, state: State<'_>) -> Result<(), std::io::Error> {
        assert_eq!(capture.capture(), Ok(true));
        drop(state);
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    }

    #[test]
    fn explicit_state_drops_before_the_original_failure_scope() {
        let observed = Cell::new(false);
        let result = with_typed_failure_state(State(&observed), fail);
        assert!(
            matches!(result, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        assert!(observed.get());
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }
}
