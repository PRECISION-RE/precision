use precision_operations::OperationError;
use precision_resource_bounds::ResourceBoundError;
use std::error::Error;

pub(super) fn cause<T: Error + 'static>(error: &OperationError) -> &T {
    let mut cause: &(dyn Error + 'static) = error;
    loop {
        if let Some(typed) = cause.downcast_ref::<T>() {
            return typed;
        }
        cause = cause
            .source()
            .expect("refusal retains its original typed cause");
    }
}

pub(super) fn hosted_bound(error: &OperationError, expected: ResourceBoundError) {
    let OperationError::Pass(hosted) = error else {
        panic!("shared execution refusal must retain its actual host failure")
    };
    assert_eq!(
        hosted.identity().name(),
        precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME
    );
    assert_eq!(*cause::<ResourceBoundError>(error), expected);
}

pub(super) fn coordination_bound(error: &OperationError, expected: ResourceBoundError) {
    let OperationError::NativeProducer(precision_operations::NativeProducerError::Coordination(
        precision_pass_host::PassStop::Bound(bound),
    )) = error
    else {
        panic!("global refusal must retain its original coordination bound")
    };
    assert_eq!(*bound, expected);
}
