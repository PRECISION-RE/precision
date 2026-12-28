use crate::TypeShape;
use precision_binary_model::BitCount;

/// Independently resolved shape and complete width, either of which may be unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, bon::Builder)]
pub struct TypeDefinition {
    shape: Option<TypeShape>,
    size: Option<BitCount>,
}
impl TypeDefinition {
    /// Resolved semantic shape.
    #[must_use]
    pub const fn shape(self) -> Option<TypeShape> {
        self.shape
    }
    /// Resolved complete width; zero is distinct from unavailable.
    #[must_use]
    pub const fn size(self) -> Option<BitCount> {
        self.size
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_definitions_preserve_zero_and_absence() {
        let empty = TypeDefinition::default();
        assert_eq!(empty.shape(), None);
        assert_eq!(empty.size(), None);
        let zero = TypeDefinition::builder().size(BitCount::new(0)).build();
        assert_eq!(zero.size(), Some(BitCount::new(0)));
        assert_eq!(zero.shape(), None);
    }
}
