//! The api-response-size limit is advised against pass memory and the request size, never refused.

use precision_resource_bounds::{ResourceBound, ResourceBounds, ResponseSizeAdvisory};

#[test]
fn the_default_limits_give_no_response_size_advisory() {
    assert_eq!(ResourceBounds::default().response_size_advisories(), []);
}

#[test]
fn a_response_limit_above_pass_memory_is_advised_with_both_values() {
    let bounds = ResourceBounds::builder()
        .api_request_size_bytes(4)
        .api_response_size_bytes(9)
        .pass_memory_bytes(8)
        .build();
    assert_eq!(
        bounds.response_size_advisories(),
        [ResponseSizeAdvisory::AbovePassMemory {
            response_size: 9,
            pass_memory: 8,
        }]
    );
    assert!(bounds.check(ResourceBound::ApiResponseSize, 9).is_ok());
}

#[test]
fn a_response_limit_below_the_request_limit_is_advised_with_both_values() {
    let bounds = ResourceBounds::builder()
        .api_request_size_bytes(5)
        .api_response_size_bytes(4)
        .build();
    assert_eq!(
        bounds.response_size_advisories(),
        [ResponseSizeAdvisory::BelowRequestSize {
            response_size: 4,
            request_size: 5,
        }]
    );
}

#[test]
fn both_advisories_are_reported_when_both_relations_fail() {
    let bounds = ResourceBounds::builder()
        .api_request_size_bytes(7)
        .api_response_size_bytes(6)
        .pass_memory_bytes(5)
        .build();
    assert_eq!(
        bounds.response_size_advisories(),
        [
            ResponseSizeAdvisory::AbovePassMemory {
                response_size: 6,
                pass_memory: 5,
            },
            ResponseSizeAdvisory::BelowRequestSize {
                response_size: 6,
                request_size: 7,
            },
        ]
    );
}

#[test]
fn a_response_limit_equal_to_pass_memory_and_to_the_request_limit_is_not_advised() {
    let bounds = ResourceBounds::builder()
        .api_request_size_bytes(6)
        .api_response_size_bytes(6)
        .pass_memory_bytes(6)
        .build();
    assert_eq!(bounds.response_size_advisories(), []);
}
