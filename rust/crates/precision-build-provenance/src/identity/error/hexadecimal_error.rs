use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize)]
#[serde(remote = "base16ct::Error")]
enum HexadecimalError {
    InvalidEncoding,
    InvalidLength,
}

pub(super) fn serialize<S: Serializer>(
    error: &base16ct::Error,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    HexadecimalError::serialize(error, serializer)
}
pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<base16ct::Error, D::Error> {
    HexadecimalError::deserialize(deserializer)
}
