/// Refusal while preparing an original producer memory binding.
#[derive(Debug, thiserror::Error)]
pub enum ProducerMemoryBindingError<E: std::error::Error + 'static> {
    /// The original preparation checkpoint stopped the operation.
    #[error("producer memory binding stopped")]
    Stopped(#[source] E),
    /// An original resource declaration or capacity refused preparation.
    #[error("producer memory admission failed")]
    Resource(#[source] super::ResourceRunError),
    /// Allocation failed after the original account admitted the backing.
    #[error("producer memory descriptor allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The proposed parent did not carry a complete original binding.
    #[error("producer memory parent has no original binding")]
    ParentUnbound,
    /// Descriptor count or requested layout exceeds the platform representation.
    #[error("producer memory descriptor layout cannot be represented")]
    DescriptorLayoutOverflow,
    /// A producer binding had already been installed.
    #[error("producer memory binding was already installed")]
    AlreadyBound,
}
