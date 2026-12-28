use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

use precision_fixtures::finite_json;

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel)]
#[serde(try_from = "CheckedSource<T>", deny_unknown_fields)]
#[wire(view = CheckedView, source = CheckedSource)]
struct Checked<T> {
    #[serde(rename = "renamed")]
    value: T,
    count: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional: Option<u8>,
    #[serde(skip)]
    ignored: (),
}

impl<T> TryFrom<CheckedSource<T>> for Checked<T> {
    type Error = std::num::ParseIntError;

    fn try_from(source: CheckedSource<T>) -> Result<Self, Self::Error> {
        source.count.parse::<std::num::NonZeroU8>()?;
        Ok(Self {
            value: source.value,
            count: source.count,
            optional: source.optional,
            ignored: source.ignored,
        })
    }
}

#[test]
fn generated_generic_source_preserves_actual_serde_fields_and_checked_conversion() {
    let source = serde_json::json!({"renamed": 7, "count": "1"});
    let checked: Checked<u8> = serde_json::from_value(source.clone()).unwrap();
    assert_eq!(serde_json::to_value(&checked).unwrap(), source);
    assert_eq!(finite_json(&checked), source);
    assert_eq!(checked.optional, None);
    let with_optional = serde_json::json!({"renamed": 9, "count": "255", "optional": 3});
    let checked: Checked<u64> = serde_json::from_value(with_optional.clone()).unwrap();
    assert_eq!(finite_json(&checked), with_optional);
    for invalid in [
        serde_json::json!({"renamed": 7, "count": "0"}),
        serde_json::json!({"renamed": 7, "count": "256"}),
        serde_json::json!({"renamed": 7, "count": "1", "extra": 0}),
    ] {
        assert!(serde_json::from_value::<Checked<u8>>(invalid).is_err());
    }
    assert!(
        serde_json::from_str::<Checked<u8>>(r#"{"renamed":7,"renamed":8,"count":"1"}"#,).is_err()
    );
}
