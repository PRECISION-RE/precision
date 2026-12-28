use super::BuildInstanceParseError;
use crate::constants::{BUILD_INSTANCE_BYTES, BUILD_INSTANCE_HEX_BYTES};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Fresh transaction marker, independent of the final executable's content digest.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BuildInstance([u8; BUILD_INSTANCE_BYTES]);

impl BuildInstance {
    /// Marker from a successfully filled system-random transaction buffer.
    pub const fn from_random_bytes(bytes: [u8; BUILD_INSTANCE_BYTES]) -> Self {
        Self(bytes)
    }
}

impl fmt::Display for BuildInstance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&base16ct::lower::encode_string(&self.0))
    }
}
impl fmt::Debug for BuildInstance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "BuildInstance({self})")
    }
}
impl FromStr for BuildInstance {
    type Err = BuildInstanceParseError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.len() != BUILD_INSTANCE_HEX_BYTES {
            return Err(BuildInstanceParseError::WrongLength { actual: text.len() });
        }
        let mut bytes = [0; BUILD_INSTANCE_BYTES];
        base16ct::lower::decode(text, &mut bytes).map_err(BuildInstanceParseError::Encoding)?;
        Ok(Self(bytes))
    }
}
impl TryFrom<String> for BuildInstance {
    type Error = BuildInstanceParseError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
impl From<BuildInstance> for String {
    fn from(instance: BuildInstance) -> Self {
        instance.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markers_preserve_all_bytes_and_refuse_wrong_length_or_encoding() {
        let instance = BuildInstance::from_random_bytes([0xab; BUILD_INSTANCE_BYTES]);
        assert_eq!(
            instance.to_string().parse::<BuildInstance>().unwrap(),
            instance
        );
        assert!(matches!(
            "ab".parse::<BuildInstance>(),
            Err(BuildInstanceParseError::WrongLength { actual: 2 })
        ));
        assert!(matches!(
            "AB".repeat(BUILD_INSTANCE_BYTES).parse::<BuildInstance>(),
            Err(BuildInstanceParseError::Encoding(_))
        ));
        assert_eq!(
            serde_json::from_str::<BuildInstance>(&serde_json::to_string(&instance).unwrap())
                .unwrap(),
            instance
        );
    }
}
