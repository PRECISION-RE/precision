use std::cell::Cell;
use std::num::NonZeroU64;
use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::{StoreRead, TableInspection, TableName};

use super::family_name::{
    DerivedTableName, FamilyGeneration, FamilyRole, classify_table_name, family_table_name_length,
    write_family_table_name,
};
use crate::derived::{
    IsolationBuffer, LEGACY_DERIVED_ATTESTATIONS_TABLE, LEGACY_DERIVED_CATALOG_TABLE,
    LEGACY_DERIVED_ELEMENTS_TABLE, LEGACY_DERIVED_ITEMS_TABLE, LEGACY_DERIVED_NAMESPACES_TABLE,
    LEGACY_DERIVED_OWNERS_TABLE, checked_checkpoint, projection_entry,
};
use crate::{DerivedError, JournalError};

/// The delivered row shape's table of a role.
const fn legacy_table(role: FamilyRole) -> TableName<'static> {
    match role {
        FamilyRole::Catalog => LEGACY_DERIVED_CATALOG_TABLE,
        FamilyRole::Namespaces => LEGACY_DERIVED_NAMESPACES_TABLE,
        FamilyRole::Items => LEGACY_DERIVED_ITEMS_TABLE,
        FamilyRole::Owners => LEGACY_DERIVED_OWNERS_TABLE,
        FamilyRole::Elements => LEGACY_DERIVED_ELEMENTS_TABLE,
        FamilyRole::Attestations => LEGACY_DERIVED_ATTESTATIONS_TABLE,
    }
}

/// Legacy roles that hold row payload: a populated one is a row shape with confirmed or pending state.
const LEGACY_ROW_PAYLOAD_ROLES: [FamilyRole; 4] = [
    FamilyRole::Namespaces,
    FamilyRole::Items,
    FamilyRole::Owners,
    FamilyRole::Elements,
];

/// What the derived tables of a store actually hold, observed without creating any table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LayoutContent<'names> {
    /// Every derived table of either layout is missing: nothing to classify.
    Absent,
    /// Only the monolithic catalog root, its attestations or empty row tables: no unique row payload.
    NoRowPayload,
    /// Populated row payload tables of the delivered row shape.
    RowPayload {
        /// Role names of the populated row payload tables.
        roles: [Option<&'static str>; LEGACY_ROW_PAYLOAD_ROLES.len()],
    },
    /// A table of this name has another kind or other key and value types.
    Mismatched {
        /// Name of the table that does not match.
        role: LayoutName<'names>,
    },
    /// Family tables exist beside legacy derived tables: a mixed store.
    Mixed,
    /// Tables of the family layout exist.
    FamilyTables,
    /// Derived names that the grammar reserves: no build writes them, so the store is refused before any content.
    Reserved,
}

/// A name retained literally when it has no canonical family identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutName<'name> {
    Literal(&'name str),
    Family(FamilyRole, FamilyGeneration),
}

impl LayoutName<'_> {
    pub(crate) fn len(self) -> usize {
        match self {
            Self::Literal(name) => name.len(),
            Self::Family(role, generation) => family_table_name_length(role, generation),
        }
    }

    pub(crate) fn copy(self) -> Result<String, DerivedError> {
        let mut name = String::new();
        name.try_reserve_exact(self.len())
            .map_err(|source| DerivedError::CatalogPlanAllocation { source })?;
        match self {
            Self::Literal(literal) => name.push_str(literal),
            Self::Family(role, generation) => write_family_table_name(&mut name, role, generation),
        }
        Ok(name)
    }
}

/// One canonical family table in backend metadata order.
pub(crate) struct LayoutTable {
    role: FamilyRole,
    // Keep the full generation at byte alignment beside the role and presence flag.
    generation: [u8; size_of::<u64>()],
    pub(crate) present: Cell<bool>,
}

impl LayoutTable {
    fn new(role: FamilyRole, generation: FamilyGeneration) -> Self {
        Self {
            role,
            generation: generation.get().to_ne_bytes(),
            present: Cell::new(false),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "the bytes come from a validated, positive generation"
    )]
    pub(crate) const fn generation(&self) -> FamilyGeneration {
        let generation = NonZeroU64::new(u64::from_ne_bytes(self.generation))
            .expect("an inventory entry holds a validated family generation");
        FamilyGeneration::new(generation)
    }

    pub(crate) const fn name(&self) -> LayoutName<'static> {
        LayoutName::Family(self.role, self.generation())
    }
}

/// The layout inventory and the admission of the exceptional names it must retain.
pub(crate) struct LayoutInventory<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    rows: IsolationBuffer<'memory, 'resources, A, LayoutTable>,
    reserved: IsolationBuffer<'memory, 'resources, A, String>,
    _names: MemoryReservation<'memory, 'resources, A>,
}

/// A second metadata pass borrows the existing prefix while its family identities agree.
pub(crate) enum RefreshedFamilyTables<'tables, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Borrowed(&'tables [LayoutTable]),
    Owned(IsolationBuffer<'memory, 'resources, A, LayoutTable>),
}

impl<A: ResourceAdmission + ?Sized> RefreshedFamilyTables<'_, '_, '_, A> {
    pub(crate) fn tables(&self) -> &[LayoutTable] {
        match self {
            Self::Borrowed(tables) => tables,
            Self::Owned(tables) => &tables.entries,
        }
    }
}

impl<'memory, 'resources, A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>
    LayoutInventory<'memory, 'resources, A>
{
    pub(crate) fn read(
        reader: &impl StoreRead,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let names = memory.reserve(0);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut names = names.map_err(Into::<DerivedError>::into)?;
        let mut rows = IsolationBuffer::new(memory);
        let mut reserved = IsolationBuffer::new(memory);
        let mut stopped = None;
        reader.visit_table_metadata(&mut |raw| {
            let collected = (|| -> Result<ControlFlow<()>, JournalError> {
                if projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let metadata = raw.validate()?;
                let name = metadata.name.as_str();
                match classify_table_name(name) {
                    DerivedTableName::Family { role, generation } => {
                        rows.push_checked(LayoutTable::new(role, generation))
                    }
                    DerivedTableName::Reserved(_) => {
                        if reserved.reserve_next_checked()?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let admitted = names.grow(name.len() as u64);
                        if projection_entry()?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        admitted.map_err(Into::<DerivedError>::into)?;
                        reserved.entries.push(LayoutName::Literal(name).copy()?);
                        Ok(ControlFlow::Continue(()))
                    }
                    DerivedTableName::Foreign | DerivedTableName::Legacy(_) => {
                        Ok(ControlFlow::Continue(()))
                    }
                }
            })();
            match collected {
                Ok(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                outcome => {
                    stopped = Some(outcome);
                    ControlFlow::Break(())
                }
            }
        })?;
        if let Some(outcome) = stopped {
            return Ok(outcome?.map_continue(|()| Self {
                rows,
                reserved,
                _names: names,
            }));
        }
        Ok(
            checked_checkpoint(&mut || checkpoint())?.map_continue(|()| Self {
                rows,
                reserved,
                _names: names,
            }),
        )
    }

    pub(crate) fn tables(&self) -> &[LayoutTable] {
        &self.rows.entries
    }

    /// Refreshes family identities through one complete backend enumeration.
    /// Reserved-name and content evidence stays on the original inventory.
    pub(crate) fn refresh_families<'tables>(
        &'tables self,
        reader: &impl StoreRead,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RefreshedFamilyTables<'tables, 'memory, 'resources, A>>, JournalError>
    {
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let original = self.tables();
        let mut matched = 0;
        let mut replacement: Option<IsolationBuffer<'_, '_, A, LayoutTable>> = None;
        let mut stopped = None;
        reader.visit_table_metadata(&mut |raw| {
            let checked = (|| -> Result<ControlFlow<()>, JournalError> {
                if projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let metadata = raw.validate()?;
                let DerivedTableName::Family { role, generation } =
                    classify_table_name(metadata.name.as_str())
                else {
                    return Ok(ControlFlow::Continue(()));
                };
                if let Some(replacement) = &mut replacement {
                    return replacement.push_checked(LayoutTable::new(role, generation));
                }
                if original
                    .get(matched)
                    .is_some_and(|table| table.role == role && table.generation() == generation)
                {
                    matched += 1;
                    return Ok(ControlFlow::Continue(()));
                }
                let count = matched
                    .checked_add(1)
                    .ok_or(JournalError::IsolationDiagnosticLayout)?;
                let mut current = IsolationBuffer::new(memory);
                if current.reserve_checked(count)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                // Only a matching original entry advances the prefix.
                let (prefix, _) = original.split_at(matched);
                current.entries.extend(
                    prefix
                        .iter()
                        .map(|table| LayoutTable::new(table.role, table.generation())),
                );
                current.entries.push(LayoutTable::new(role, generation));
                replacement = Some(current);
                Ok(ControlFlow::Continue(()))
            })();
            match checked {
                Ok(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                stopped_here => {
                    stopped = Some(stopped_here);
                    ControlFlow::Break(())
                }
            }
        })?;
        if let Some(outcome) = stopped {
            return outcome.map(|_| ControlFlow::Break(()));
        }
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(replacement.map_or_else(
            || RefreshedFamilyTables::Borrowed(original.split_at(matched).0),
            RefreshedFamilyTables::Owned,
        )))
    }

    pub(crate) fn reserved(&self) -> &[String] {
        &self.reserved.entries
    }
}

/// Classifies the derived tables of a store by their actual content, through noncreating inspection only.
///
/// A reserved name outranks everything, mismatch outranks row payload, row payload outranks family tables, and
/// family tables outrank the legacy remainder; a store with no derived table at all is absent.
///
/// # Errors
///
/// The store error of an inspection or of a table name the store cannot validate.
pub(crate) fn classify_layout<A>(
    reader: &impl StoreRead,
    inventory: &LayoutInventory<'_, '_, A>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), LayoutContent<'static>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if !inventory.reserved().is_empty() {
        return Ok(ControlFlow::Continue(LayoutContent::Reserved));
    }
    let mut row_payload = [None; LEGACY_ROW_PAYLOAD_ROLES.len()];
    let mut legacy_present = false;
    for role in FamilyRole::ALL {
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match reader.inspect_table(legacy_table(role))? {
            TableInspection::Mismatched => {
                return Ok(ControlFlow::Continue(LayoutContent::Mismatched {
                    role: LayoutName::Literal(role.name()),
                }));
            }
            TableInspection::Populated => {
                legacy_present = true;
                if let Some((_, entry)) = LEGACY_ROW_PAYLOAD_ROLES
                    .iter()
                    .zip(&mut row_payload)
                    .find(|(payload, _)| **payload == role)
                {
                    *entry = Some(role.name());
                }
            }
            TableInspection::Empty | TableInspection::Missing => {}
        }
    }
    if row_payload.iter().any(Option::is_some) {
        return Ok(ControlFlow::Continue(LayoutContent::RowPayload {
            roles: row_payload,
        }));
    }
    let mut family_present = false;
    for table in inventory.tables() {
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let role = table.name();
        let frame = memory.reserve((size_of::<String>() + role.len()) as u64);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(Into::<DerivedError>::into)?;
        let name = role.copy()?;
        match reader.inspect_table(TableName::new(&name)?)? {
            TableInspection::Mismatched => {
                return Ok(ControlFlow::Continue(LayoutContent::Mismatched { role }));
            }
            TableInspection::Missing => {}
            TableInspection::Populated | TableInspection::Empty => {
                table.present.set(true);
                family_present = true;
            }
        }
    }
    let content = match (family_present, legacy_present) {
        (true, true) => LayoutContent::Mixed,
        (true, false) => LayoutContent::FamilyTables,
        (false, true) => LayoutContent::NoRowPayload,
        (false, false) => LayoutContent::Absent,
    };
    Ok(ControlFlow::Continue(content))
}

/// The family-layout tables of a store with their roles and generations, read from the table metadata without
/// creating any table.
///
/// # Errors
///
/// The store error of the metadata visit, or of a table whose identity does not validate.
pub(crate) fn family_tables(
    reader: &impl StoreRead,
) -> Result<Vec<(String, FamilyRole, FamilyGeneration)>, JournalError> {
    Ok(derived_names(reader)?
        .into_iter()
        .filter_map(|(name, kind)| match kind {
            DerivedTableName::Family { role, generation } => Some((name, role, generation)),
            DerivedTableName::Foreign
            | DerivedTableName::Legacy(_)
            | DerivedTableName::Reserved(_) => None,
        })
        .collect())
}

/// Every table of the store whose name belongs to the derived grammar, whatever its kind, with the role its name
/// spells: the legacy names, the family names of every generation and the reserved names.
///
/// # Errors
///
/// The store error of the metadata visit, or of a table whose identity does not validate.
pub(crate) fn derived_tables(
    reader: &impl StoreRead,
) -> Result<Vec<(String, FamilyRole)>, JournalError> {
    Ok(derived_names(reader)?
        .into_iter()
        .filter_map(|(name, kind)| match kind {
            DerivedTableName::Legacy(role)
            | DerivedTableName::Family { role, .. }
            | DerivedTableName::Reserved(role) => Some((name, role)),
            DerivedTableName::Foreign => None,
        })
        .collect())
}

/// Every table of the store whose name belongs to the derived grammar, with its classification.
///
/// # Errors
///
/// The store error of the metadata visit, or of a table whose identity does not validate.
fn derived_names(reader: &impl StoreRead) -> Result<Vec<(String, DerivedTableName)>, JournalError> {
    let mut names = Vec::new();
    let mut failure = None;
    reader.visit_table_metadata(&mut |raw| match raw.validate() {
        Ok(metadata) => {
            let name = metadata.name.as_str();
            match classify_table_name(name) {
                DerivedTableName::Foreign => {}
                kind => names.push((name.to_owned(), kind)),
            }
            ControlFlow::Continue(())
        }
        Err(error) => {
            failure = Some(error);
            ControlFlow::Break(())
        }
    })?;
    match failure {
        Some(error) => Err(JournalError::from(error)),
        None => Ok(names),
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::ResourceBounds;
    use precision_store::{Store, StoreWriter};
    use precision_store_redb::RedbStore;

    use super::*;

    #[test]
    fn the_six_canonical_tables_fit_the_original_open_bound() {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
        let mut writer = store.write().unwrap();
        for role in FamilyRole::ALL {
            let name = LayoutName::Family(role, FamilyGeneration::FIRST)
                .copy()
                .unwrap();
            writer
                .put(TableName::new(&name).unwrap(), b"row", b"value")
                .unwrap();
        }
        writer.commit().unwrap();

        let reader = store.read().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(400).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(inventory) =
            LayoutInventory::read(&reader, &memory, &|| Ok(())).unwrap()
        else {
            panic!("canonical table inventory stopped");
        };
        let table_count = inventory.tables().len();
        assert_eq!(table_count, FamilyRole::ALL.len());
        assert_eq!(inventory.reserved().len(), 0);
        assert_eq!(
            classify_layout(&reader, &inventory, &memory, &|| Ok(())).unwrap(),
            ControlFlow::Continue(LayoutContent::FamilyTables),
        );
        assert!(
            inventory.tables().iter().all(|table| {
                table.generation() == FamilyGeneration::FIRST && table.present.get()
            })
        );
        let retained = memory.retained_bytes();
        let unchanged = inventory
            .refresh_families(&reader, &memory, &|| Ok(()))
            .unwrap()
            .continue_value()
            .expect("family refresh completes");
        assert!(std::ptr::eq(unchanged.tables(), inventory.tables()));
        assert_eq!(memory.retained_bytes(), retained);
        drop(unchanged);
        drop(reader);

        let omitted = inventory.tables()[0].name();
        let name = omitted.copy().unwrap();
        let mut writer = store.write().unwrap();
        writer.drop_table(TableName::new(&name).unwrap()).unwrap();
        writer.commit().unwrap();
        let reader = store.read().unwrap();
        let changed = inventory
            .refresh_families(&reader, &memory, &|| Ok(()))
            .unwrap()
            .continue_value()
            .expect("changed family refresh completes");
        assert!(matches!(changed, RefreshedFamilyTables::Owned(_)));
        assert_eq!(changed.tables().len(), table_count - 1);
        assert!(changed.tables().iter().all(|table| table.name() != omitted));
        drop(changed);
        assert_eq!(memory.retained_bytes(), retained);
        drop(inventory);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
