use std::ops::ControlFlow;

use precision_store::{TableName, TableNameError};

use crate::schema::{
    FamilyGeneration, FamilyRole, family_table_name_length, write_family_table_name,
};

/// A generation's canonical table names. The first generation uses static names;
/// other generations share one backing for all six spellings.
#[derive(Debug)]
pub(crate) struct FamilyTables {
    generation: FamilyGeneration,
    names: String,
}

impl FamilyTables {
    /// The first generation borrows all its canonical table names.
    pub(crate) const fn first() -> Self {
        Self {
            generation: FamilyGeneration::FIRST,
            names: String::new(),
        }
    }

    /// The tables of `generation`.
    pub(crate) fn of(generation: FamilyGeneration) -> Self {
        let mut names = String::with_capacity(Self::backing_bytes(generation));
        if generation != FamilyGeneration::FIRST {
            for role in FamilyRole::ALL {
                write_family_table_name(&mut names, role, generation);
            }
        }
        Self { generation, names }
    }

    /// Builds the names after their complete backing has been admitted.
    ///
    /// # Errors
    /// Original checkpoint or name allocation refusal.
    pub(super) fn try_of_until<Stopped>(
        generation: FamilyGeneration,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<Stopped>, crate::JournalError>,
    ) -> Result<ControlFlow<Stopped, Self>, crate::JournalError> {
        let mut names = String::new();
        for role in FamilyRole::ALL {
            if let ControlFlow::Break(stopped) = checkpoint()? {
                return Ok(ControlFlow::Break(stopped));
            }
            if generation != FamilyGeneration::FIRST {
                if names.is_empty() {
                    names
                        .try_reserve_exact(Self::backing_bytes(generation))
                        .map_err(|source| crate::DerivedError::CatalogPlanAllocation { source })?;
                }
                write_family_table_name(&mut names, role, generation);
            }
        }
        Ok(ControlFlow::Continue(Self { generation, names }))
    }

    /// Requested owned backing for all the spellings of a generation.
    pub(crate) fn backing_bytes(generation: FamilyGeneration) -> usize {
        if generation == FamilyGeneration::FIRST {
            return 0;
        }
        FamilyRole::ALL
            .into_iter()
            .map(|role| family_table_name_length(role, generation))
            .sum()
    }

    /// The generation these tables belong to.
    pub(crate) const fn generation(&self) -> FamilyGeneration {
        self.generation
    }

    /// The table of a family role in this generation.
    pub(crate) fn table(&self, role: FamilyRole) -> Result<TableName<'_>, TableNameError> {
        if self.generation == FamilyGeneration::FIRST {
            return TableName::new(role.first_generation_name());
        }
        let start: usize = FamilyRole::ALL
            .into_iter()
            .take_while(|preceding| *preceding != role)
            .map(|preceding| family_table_name_length(preceding, self.generation))
            .sum();
        let end = start + family_table_name_length(role, self.generation);
        TableName::new(&self.names[start..end])
    }

    /// The catalogue root table of this generation.
    pub(crate) fn catalog(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Catalog)
    }

    /// The namespace header table of this generation.
    pub(crate) fn namespaces(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Namespaces)
    }

    /// The item table of this generation.
    pub(crate) fn items(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Items)
    }

    /// The claim owner index of this generation.
    pub(crate) fn owners(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Owners)
    }

    /// The element index of this generation.
    pub(crate) fn elements(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Elements)
    }

    /// The producing attestation table of this generation.
    pub(crate) fn attestations(&self) -> Result<TableName<'_>, TableNameError> {
        self.table(FamilyRole::Attestations)
    }
}

#[cfg(test)]
mod tests {
    use super::FamilyTables;
    use crate::derived::{DERIVED_ATTESTATIONS_TABLE, DERIVED_CATALOG_TABLE};
    use crate::schema::FamilyGeneration;
    use std::num::NonZeroU64;

    #[test]
    fn the_first_generation_names_the_tables_the_first_build_wrote() {
        let tables = FamilyTables::of(FamilyGeneration::FIRST);
        assert_eq!(tables.generation(), FamilyGeneration::FIRST);
        assert_eq!(
            tables.catalog().unwrap().as_str(),
            DERIVED_CATALOG_TABLE.as_str()
        );
        assert_eq!(
            tables.namespaces().unwrap().as_str(),
            "derived-namespaces-g1"
        );
        assert_eq!(tables.items().unwrap().as_str(), "derived-items-g1");
        assert_eq!(tables.owners().unwrap().as_str(), "derived-owners-g1");
        assert_eq!(tables.elements().unwrap().as_str(), "derived-elements-g1");
        assert_eq!(
            tables.attestations().unwrap().as_str(),
            DERIVED_ATTESTATIONS_TABLE.as_str()
        );
    }

    #[test]
    fn another_generation_names_other_tables() {
        let second = FamilyGeneration::new(NonZeroU64::new(2).unwrap());
        let tables = FamilyTables::of(second);
        assert_eq!(
            tables.namespaces().unwrap().as_str(),
            "derived-namespaces-g2"
        );
        assert_eq!(tables.items().unwrap().as_str(), "derived-items-g2");
        assert_eq!(tables.owners().unwrap().as_str(), "derived-owners-g2");
        assert_eq!(tables.elements().unwrap().as_str(), "derived-elements-g2");
        assert_eq!(
            tables.attestations().unwrap().as_str(),
            "derived-attestations-g2"
        );
    }
}
