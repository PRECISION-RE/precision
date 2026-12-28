//! Typed immediate causes retained through public metadata and pass recovery.

use std::error::Error;

use precision_binary_model::VirtualAddress;
use precision_msvc::{
    FuncInfoCount, MsvcExceptionError, MsvcMetadataDiagnostic, MsvcMetadataError, MsvcRecoveryError,
};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

#[test]
fn exception_recovery_retains_each_immediate_typed_cause_after_diagnostic_round_trip() {
    let address = VirtualAddress::new(0x0040_2000);
    let metadata = MsvcMetadataError::from(MsvcExceptionError::NegativeCount {
        address,
        field: FuncInfoCount::MaxState,
        count: -2,
    });
    let display = metadata.to_string();
    let diagnostic = MsvcMetadataDiagnostic::builder()
        .address(address)
        .cause(metadata)
        .build();
    let encoded = serde_json::to_vec(&diagnostic).unwrap();
    let restored: MsvcMetadataDiagnostic = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
    assert_eq!(restored.address, address);
    let recovery = MsvcRecoveryError::from(restored.cause);
    let metadata = recovery
        .source()
        .unwrap()
        .downcast_ref::<MsvcMetadataError>()
        .unwrap();
    let exception = metadata
        .source()
        .unwrap()
        .downcast_ref::<MsvcExceptionError>()
        .unwrap();
    assert!(
        matches!(exception, MsvcExceptionError::NegativeCount { address: actual, count: -2, .. } if *actual == address)
    );
    assert!(exception.source().is_none());
    assert_eq!(recovery.to_string(), display);
    let direct = MsvcRecoveryError::from(MsvcExceptionError::NegativeCount {
        address,
        field: FuncInfoCount::MaxState,
        count: -2,
    });
    assert!(direct.source().unwrap().is::<MsvcMetadataError>());
}

#[test]
fn encoding_recovery_retains_metadata_and_original_native_utf8_bytes() {
    let address = VirtualAddress::new(0x0040_2000);
    let invalid = vec![b'a', 0xff];
    let source = String::from_utf8(invalid.clone()).unwrap_err();
    let diagnostic = MsvcMetadataDiagnostic::builder()
        .address(address)
        .cause(MsvcMetadataError::NameEncoding { address, source })
        .build();
    let encoded = serde_json::to_vec(&diagnostic).unwrap();
    let restored: MsvcMetadataDiagnostic = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
    let display = restored.cause.to_string();
    let recovery = MsvcRecoveryError::from(restored.cause);
    let metadata = recovery
        .source()
        .unwrap()
        .downcast_ref::<MsvcMetadataError>()
        .unwrap();
    assert!(
        matches!(metadata, MsvcMetadataError::NameEncoding { address: actual, .. } if *actual == address)
    );
    let native = metadata
        .source()
        .unwrap()
        .downcast_ref::<std::string::FromUtf8Error>()
        .unwrap();
    assert_eq!(native.as_bytes(), invalid);
    assert_eq!(native.utf8_error().valid_up_to(), 1);
    assert_eq!(native.utf8_error().error_len(), Some(1));
    assert_eq!(recovery.to_string(), display);
}

#[test]
fn resource_recovery_retains_pass_stop_and_exact_resource_fields() {
    let bounds = ResourceBounds::builder()
        .pass_time_budget_ms(60_000)
        .build();
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let stop = PassBudget::new(&context)
        .check_payload(usize::MAX)
        .unwrap_err();
    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: bounds.limit(ResourceBound::PassMemory),
        attempted: u64::try_from(usize::MAX).unwrap(),
    };
    let display = stop.to_string();
    let recovery = MsvcRecoveryError::from(stop);
    let stop = recovery
        .source()
        .unwrap()
        .downcast_ref::<PassStop>()
        .unwrap();
    let PassStop::Bound(cause) = stop else {
        panic!("the real budget must preserve its resource refusal");
    };
    assert_eq!(*cause, expected);
    assert_eq!(
        stop.source()
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .unwrap(),
        &expected
    );
    assert_eq!(recovery.to_string(), display);
    assert!(cause.source().is_none());
}
