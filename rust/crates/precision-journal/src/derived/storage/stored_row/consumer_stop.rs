#[derive(Debug, thiserror::Error)]
#[error("stored row consumer stopped")]
pub(in crate::derived::storage) struct ConsumerStop;
