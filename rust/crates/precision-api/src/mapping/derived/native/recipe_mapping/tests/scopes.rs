use super::NativeRecipeMapping;
use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{FactKind, OutputScope};
use precision_fixtures::survives;
use precision_types::TypeId;
use protovalidate_buffa::Validate;
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn address_scope_keeps_original_image_and_all_fact_kinds_in_semantic_order() {
    let input = InputIdentity::of_content(b"scope-image");
    for (stage, expected_stage) in [
        (ImageStage::FileImage, "IMAGE_STAGE_FILE_IMAGE"),
        (ImageStage::RuntimeImage, "IMAGE_STAGE_RUNTIME_IMAGE"),
    ] {
        let scope = OutputScope::Address {
            input,
            stage,
            kinds: FactKind::ALL.into_iter().collect(),
        };
        let projected = NativeRecipeMapping::scope(&scope);
        projected.validate().unwrap();
        survives(&projected);
        assert_eq!(
            serde_json::to_value(projected).unwrap(),
            json!({"address":{
                "input":input.to_string(),"stage":expected_stage,
                "kinds":["FACT_KIND_NAME","FACT_KIND_COMMENT","FACT_KIND_NO_RETURN","FACT_KIND_FUNCTION_BOUNDARIES","FACT_KIND_CALL_TARGETS","FACT_KIND_CROSS_REFERENCES","FACT_KIND_SWITCH_LAYOUT","FACT_KIND_SWITCH_TARGETS","FACT_KIND_CALLING_CONVENTION","FACT_KIND_PROTOTYPE","FACT_KIND_DATA_TYPE"]
            }})
        );
    }
}

#[test]
fn type_scope_preserves_all_original_subjects_and_explicit_empty_scopes() {
    let first = TypeId::from_digest([1; 32]);
    let last = TypeId::from_digest([255; 32]);
    for (scope, expected) in [
        (
            OutputScope::Types {
                types: [last, first].into_iter().collect(),
                kinds: [FactKind::DataType, FactKind::Name].into_iter().collect(),
            },
            json!({"types":{"typeIds":[first.to_string(),last.to_string()],"kinds":["FACT_KIND_NAME","FACT_KIND_DATA_TYPE"]}}),
        ),
        (
            OutputScope::Types {
                types: BTreeSet::new(),
                kinds: BTreeSet::new(),
            },
            json!({"types":{}}),
        ),
        (
            OutputScope::Address {
                input: InputIdentity::of_content(b"empty-scope"),
                stage: ImageStage::FileImage,
                kinds: BTreeSet::new(),
            },
            json!({"address":{"input":InputIdentity::of_content(b"empty-scope").to_string(),"stage":"IMAGE_STAGE_FILE_IMAGE"}}),
        ),
    ] {
        let projected = NativeRecipeMapping::scope(&scope);
        projected.validate().unwrap();
        survives(&projected);
        assert_eq!(serde_json::to_value(projected).unwrap(), expected);
    }
}
