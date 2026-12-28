use super::super::NativeQualificationMapping;
use precision_binary_model::{AddressRange, FileOffset, StageMappingError, VirtualAddress};
use precision_fixtures::survives;
use protovalidate_buffa::Validate;
use serde_json::{Value, json};

fn check(original: StageMappingError, expected: &Value) {
    let projected = NativeQualificationMapping::mapping_failure(original);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(&serde_json::to_value(projected).unwrap(), expected);
}

#[test]
fn scalar_mapping_failures_keep_zero_presence_extreme_lengths_and_original_space() {
    check(
        StageMappingError::EmptySegment,
        &json!({"emptySegment":true}),
    );
    check(
        StageMappingError::SegmentLengthMismatch {
            file_length: u64::MAX,
            runtime_length: u64::MAX - 1,
        },
        &json!({"segmentLengthMismatch":{"fileLength":u64::MAX.to_string(),"runtimeLength":(u64::MAX-1).to_string()}}),
    );
    for value in [0, u64::MAX] {
        check(
            StageMappingError::FileOffsetOutsideMappedRanges {
                offset: FileOffset::new(value),
            },
            &json!({"fileOffsetOutsideMappedRanges":value.to_string()}),
        );
        check(
            StageMappingError::RuntimeAddressOutsideMappedRanges {
                address: VirtualAddress::new(value),
            },
            &json!({"runtimeAddressOutsideMappedRanges":value.to_string()}),
        );
    }
}

#[test]
fn overlapping_ranges_keep_each_original_stage_start_and_full_length() {
    check(
        StageMappingError::OverlappingFileRanges {
            first: AddressRange::builder()
                .start(FileOffset::new(0))
                .length(u64::MAX)
                .build()
                .unwrap(),
            second: AddressRange::builder()
                .start(FileOffset::new(u64::MAX - 1))
                .length(1)
                .build()
                .unwrap(),
        },
        &json!({"overlappingFileRanges":{
            "first":{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"length":u64::MAX.to_string()},
            "second":{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE","address":(u64::MAX-1).to_string()},"length":"1"}
        }}),
    );
    check(
        StageMappingError::OverlappingRuntimeRanges {
            first: AddressRange::builder()
                .start(VirtualAddress::new(0))
                .length(u64::MAX)
                .build()
                .unwrap(),
            second: AddressRange::builder()
                .start(VirtualAddress::new(u64::MAX - 1))
                .length(1)
                .build()
                .unwrap(),
        },
        &json!({"overlappingRuntimeRanges":{
            "first":{"start":{"stage":"IMAGE_STAGE_RUNTIME_IMAGE"},"length":u64::MAX.to_string()},
            "second":{"start":{"stage":"IMAGE_STAGE_RUNTIME_IMAGE","address":(u64::MAX-1).to_string()},"length":"1"}
        }}),
    );
}
