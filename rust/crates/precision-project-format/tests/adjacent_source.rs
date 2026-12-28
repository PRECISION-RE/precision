//! Actual adjacent decoding distinguishes direct payloads and prior Content acquisition.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_binary_model::StageRange;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum Adjacent {
    Unit,
    Optional(Option<u16>),
    Wide(i128),
    Small(u16),
    Named { value: u16 },
}
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum BufferedParent {
    Adjacent(Adjacent),
}
#[test]
fn actual_adjacent_payload_contract_depends_on_order_and_inherited_content() {
    for spelling in ["1", "-0", "170141183460469231731687303715884105727"] {
        let tag_first = format!("{{\"kind\":\"wide\",\"value\":{spelling}}}");
        let content_first = format!("{{\"value\":{spelling},\"kind\":\"wide\"}}");
        let direct = serde_json::from_str::<Adjacent>(&tag_first);
        let buffered = serde_json::from_str::<Adjacent>(&content_first);
        let inherited = serde_json::from_str::<BufferedParent>(&tag_first);
        eprintln!(
            "wide {spelling}: direct={direct:?}; content-first={buffered:?}; inherited={inherited:?}"
        );
        assert!(direct.is_ok());
        assert!(buffered.is_err());
        assert!(inherited.is_err());
    }
    for input in [
        r#"{"kind":"unit"}"#,
        r#"{"kind":"optional"}"#,
        r#"{"kind":{"unit":null}}"#,
        r#"["unit",null]"#,
    ] {
        eprintln!(
            "accepted {input}: {:?}",
            serde_json::from_str::<Adjacent>(input)
        );
        assert!(serde_json::from_str::<Adjacent>(input).is_ok());
    }
    for input in [
        r#"["unit"]"#,
        r#"["optional"]"#,
        r#"{"kind":"named","value":[1]}"#,
        r#"{"kind":{"unit":0}}"#,
        r#"{"kind":0}"#,
    ] {
        let refusal = serde_json::from_str::<Adjacent>(input).unwrap_err();
        eprintln!("refused {input}: {refusal}");
        let expected = if input == r#"{"kind":0}"# {
            serde_json::error::Category::Syntax
        } else {
            serde_json::error::Category::Data
        };
        assert_eq!(refusal.classify(), expected);
    }
    let healthy: BufferedParent = serde_json::from_str(r#"{"kind":"small","value":7}"#).unwrap();
    let BufferedParent::Adjacent(Adjacent::Small(value)) = healthy else {
        panic!("healthy buffered parent")
    };
    assert_eq!(value, 7);
}
#[test]
fn actual_stage_range_depth_distinguishes_direct_content_first_and_buffered_parent() {
    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    enum Parent {
        Range(StageRange),
    }
    let ignored = "[".repeat(130) + "0" + &"]".repeat(130);
    let payload = format!("{{\"start\":\"0\",\"length\":\"1\",\"ignored\":{ignored}}}");
    let direct = format!("{{\"stage\":\"file_image\",\"range\":{payload}}}");
    let content_first = format!("{{\"range\":{payload},\"stage\":\"file_image\"}}");
    let accepted = serde_json::from_str::<StageRange>(&direct);
    let buffered = serde_json::from_str::<StageRange>(&content_first);
    let inherited = serde_json::from_str::<Parent>(&direct);
    eprintln!(
        "real StageRange: direct={accepted:?}; content-first={buffered:?}; inherited={inherited:?}"
    );
    assert_eq!(accepted.unwrap().length(), 1);
    assert!(buffered.is_err());
    assert!(inherited.is_err());
    let healthy: Parent =
        serde_json::from_str(r#"{"stage":"file_image","range":{"start":"0","length":"1"}}"#)
            .unwrap();
    let Parent::Range(range) = healthy;
    assert_eq!(range.length(), 1);
}

#[test]
fn actual_unit_operations_distinguish_owned_and_referenced_content() {
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", content = "value", rename_all = "snake_case")]
    enum Units {
        Unit,
        Newtype(()),
    }
    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    enum RefParent {
        Units(Units),
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "outer")]
    enum OwnedParent {
        Payload { nested: Units },
    }
    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    enum RefOwnedParent {
        Parent(OwnedParent),
    }

    for (input, expected) in [
        r#"{"kind":"unit","value":{}}"#,
        r#"{"value":{},"kind":"unit"}"#,
        r#"{"kind":"newtype","value":{}}"#,
        r#"{"value":{},"kind":"newtype"}"#,
        r#"{"kind":{"unit":{}}}"#,
        r#"{"kind":{"newtype":{}},"value":null}"#,
        r#"{"kind":"newtype","value":null}"#,
    ]
    .into_iter()
    .zip([
        [false, false, false, false],
        [false, false, false, false],
        [false, false, true, true],
        [true, true, true, true],
        [false, false, true, true],
        [false, false, true, true],
        [true, true, true, true],
    ]) {
        let direct = serde_json::from_str::<Units>(input);
        let referenced = serde_json::from_str::<RefParent>(input);
        let wrapped = format!("{{\"outer\":\"Payload\",\"nested\":{input}}}");
        let owned = serde_json::from_str::<OwnedParent>(&wrapped);
        let reacquired = serde_json::from_str::<RefOwnedParent>(&wrapped);
        eprintln!(
            "unit-operation {input}: direct={direct:?}; ref={referenced:?}; owned={owned:?}; ref-owned={reacquired:?}"
        );
        assert_eq!(
            [
                direct.is_ok(),
                referenced.is_ok(),
                owned.is_ok(),
                reacquired.is_ok()
            ],
            expected,
            "{input}"
        );
        if let Ok(RefParent::Units(value)) = referenced {
            let _ = value;
        }
        if let Ok(OwnedParent::Payload { nested }) = owned {
            let _ = nested;
        }
        if let Ok(RefOwnedParent::Parent(value)) = reacquired {
            let _ = value;
        }
    }
}
