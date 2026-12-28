use std::string::FromUtf8Error;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub(super) fn serialize<S: Serializer>(
    failure: &FromUtf8Error,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    failure.as_bytes().serialize(serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<FromUtf8Error, D::Error> {
    let bytes = Vec::<u8>::deserialize(deserializer)?;
    match String::from_utf8(bytes) {
        Err(failure) => Ok(failure),
        Ok(_) => Err(D::Error::custom("UTF-8 refusal contains valid UTF-8 bytes")),
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use precision_binary_model::VirtualAddress;

    use crate::MsvcMetadataError;

    #[test]
    fn failed_bytes_restore_the_exact_native_encoding_source() {
        for bytes in [vec![0xff], vec![b'.', 0xc3], vec![b'.', 0xe1, 0x80, b'x']] {
            let source = String::from_utf8(bytes.clone()).unwrap_err();
            let native = source.utf8_error();
            let failure = MsvcMetadataError::NameEncoding {
                address: VirtualAddress::new(0x0040_2080),
                source,
            };
            let encoded = serde_json::to_vec(&failure).unwrap();
            let decoded: MsvcMetadataError = serde_json::from_slice(&encoded).unwrap();
            let restored = decoded
                .source()
                .unwrap()
                .downcast_ref::<std::string::FromUtf8Error>()
                .unwrap();
            assert_eq!(restored.as_bytes(), bytes);
            assert_eq!(restored.utf8_error(), native);
            assert_eq!(restored.to_string(), failure.source().unwrap().to_string());
            assert_eq!(serde_json::to_vec(&decoded).unwrap(), encoded);
        }
    }

    #[test]
    fn valid_utf8_cannot_manufacture_an_encoding_refusal() {
        for source in [serde_json::json!([]), serde_json::json!([65, 195, 169])] {
            let failure = MsvcMetadataError::NameEncoding {
                address: VirtualAddress::new(0x0040_2080),
                source: String::from_utf8(vec![0xff]).unwrap_err(),
            };
            let mut encoded = serde_json::to_value(failure).unwrap();
            let original = encoded
                .get_mut("NameEncoding")
                .and_then(|value| value.get_mut("source"))
                .unwrap();
            *original = source;
            assert!(serde_json::from_value::<MsvcMetadataError>(encoded).is_err());
        }
    }
}
