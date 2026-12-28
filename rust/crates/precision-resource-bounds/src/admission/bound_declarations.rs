use strum::{EnumCount as _, IntoEnumIterator as _};

use crate::ResourceBound;

use super::BoundRole;

/// Union of every resource reach site a producer may execute.
#[derive(Clone, PartialEq, Eq)]
pub struct BoundDeclarations([Option<BoundRole>; ResourceBound::COUNT]);

impl Default for BoundDeclarations {
    fn default() -> Self {
        Self([None; ResourceBound::COUNT])
    }
}

impl std::fmt::Debug for BoundDeclarations {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BoundDeclarations(")?;
        formatter.debug_map().entries(self.iter()).finish()?;
        formatter.write_str(")")
    }
}

impl BoundDeclarations {
    /// Adds a reach site; any identity site makes the bound part of identity.
    pub fn declare(&mut self, bound: ResourceBound, role: BoundRole) {
        for (candidate, current) in ResourceBound::iter().zip(&mut self.0) {
            if candidate == bound && (current.is_none() || role == BoundRole::Identity) {
                *current = Some(role);
            }
        }
    }

    /// Unions another provider's declarations without weakening an identity role.
    pub fn extend(&mut self, other: &Self) {
        for (bound, role) in other.iter() {
            self.declare(bound, role);
        }
    }

    /// Declared resources and their combined roles in registry order.
    pub fn iter(&self) -> impl Iterator<Item = (ResourceBound, BoundRole)> + '_ {
        ResourceBound::iter()
            .zip(self.0.iter().copied())
            .filter_map(|(bound, role)| role.map(|role| (bound, role)))
    }
}

impl FromIterator<(ResourceBound, BoundRole)> for BoundDeclarations {
    fn from_iter<T: IntoIterator<Item = (ResourceBound, BoundRole)>>(iter: T) -> Self {
        let mut declarations = Self::default();
        for (bound, role) in iter {
            declarations.declare(bound, role);
        }
        declarations
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator as _;

    use super::{BoundDeclarations, BoundRole, ResourceBound};

    #[test]
    fn declarations_keep_registry_order_and_identity_precedence() {
        let mut declarations = BoundDeclarations::default();
        assert_eq!(declarations.iter().count(), 0);
        declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
        declarations.declare(ResourceBound::EntryCount, BoundRole::Identity);
        assert_eq!(
            declarations.iter().collect::<Vec<_>>(),
            vec![
                (ResourceBound::EntryCount, BoundRole::Identity),
                (ResourceBound::PassMemory, BoundRole::Attestation),
            ]
        );
        assert_eq!(
            format!("{declarations:?}"),
            "BoundDeclarations({EntryCount: Identity, PassMemory: Attestation})"
        );
        let mut bounds = ResourceBound::iter().collect::<Vec<_>>();
        bounds.sort();
        for &bound in bounds.iter().rev() {
            declarations.declare(bound, BoundRole::Attestation);
            declarations.declare(bound, BoundRole::Identity);
            declarations.declare(bound, BoundRole::Attestation);
        }

        assert_eq!(
            declarations.iter().collect::<Vec<_>>(),
            bounds
                .into_iter()
                .map(|bound| (bound, BoundRole::Identity))
                .collect::<Vec<_>>()
        );
        let mut union = BoundDeclarations::default();
        union.extend(&declarations);
        assert_eq!(union, declarations);
        let weaker = [(ResourceBound::EntryCount, BoundRole::Attestation)]
            .into_iter()
            .collect();
        union.extend(&weaker);
        assert_eq!(union, declarations);
    }
}
