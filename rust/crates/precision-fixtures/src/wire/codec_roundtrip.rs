use buffa::Message;

/// Message equality after protobuf and `ProtoJSON` round trips.
pub fn survives<M>(message: &M)
where
    M: Message + serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let binary = M::decode_from_slice(&message.encode_to_vec()).unwrap();
    let json: M = serde_json::from_str(&serde_json::to_string(message).unwrap()).unwrap();
    assert_eq!(&binary, message);
    assert_eq!(&json, message);
}
