/// Typed refusal of a store whose derived representation this build does not admit. The refused store is left
/// unchanged; the remedy is the operator's explicit lift, never a silent discard.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreLayoutRefusal {
    /// Populated row payload tables of the delivered row shape: their confirmed state has no canonical copy.
    #[error(
        "the row payload tables {roles:?} hold entries of the row shape; the store is refused unchanged"
    )]
    RowPayload {
        /// Role names of the populated row payload tables.
        roles: Vec<&'static str>,
    },
    /// A table of a derived role has another kind or other key and value types.
    #[error(
        "the table {role} does not have the layout of its role; the store is refused unchanged"
    )]
    Mismatched {
        /// Name of the table that does not match.
        role: String,
    },
    /// Family tables exist without the layout control that admits them.
    #[error(
        "the family tables {roles:?} exist without a layout control; the store is refused unchanged"
    )]
    FamilyWithoutControl {
        /// Names of the family tables that exist.
        roles: Vec<String>,
    },
    /// Table names the derived grammar reserves: a role name with a suffix no build writes.
    #[error(
        "the table names {names:?} are reserved by the derived grammar; the store is refused unchanged"
    )]
    ReservedTableName {
        /// Names of the reserved tables.
        names: Vec<String>,
    },
    /// Derived tables exist in a store without a schema version: no admission can be proved.
    #[error(
        "derived tables exist in a store without a schema version; the store is refused unchanged"
    )]
    WithoutSchema,
    /// A layout control exists beside a schema older than the one that writes it.
    #[error("a layout control exists beside an older schema; the store is refused unchanged")]
    ControlOnOlderSchema,
    /// Legacy derived tables exist beside a valid layout control: a mixed store, refused unchanged.
    #[error(
        "legacy derived tables exist beside a valid layout control; the store is refused unchanged"
    )]
    LegacyBesideControl,
    /// A layout control exists without the layout selector that names its generation: refused unchanged.
    #[error("a layout control exists without its layout selector; the store is refused unchanged")]
    LayoutSelectorMissing,
    /// The layout selector names a generation whose family descriptor is missing: refused unchanged.
    #[error(
        "the family descriptor of the selected generation is missing; the store is refused unchanged"
    )]
    FamilyDescriptorMissing,
    /// The layout selector names a generation whose family is sealed: new allocations cannot target it.
    #[error(
        "the selected family generation {generation} is sealed; the store is refused unchanged"
    )]
    SelectedFamilySealed {
        /// The selected generation.
        generation: u64,
    },
    /// Namespaces exist whose route is missing: the store is refused unchanged; the remedy is the operator lift.
    #[error("{count} namespaces have no route to their generation; the store is refused unchanged")]
    NamespaceWithoutRoute {
        /// Number of namespaces without a route.
        count: u64,
    },
    /// Routes exist that reach no header: the family they name is not active, or holds no header for the namespace.
    #[error(
        "{count} namespace routes reach no header in an active family; the store is refused unchanged"
    )]
    RouteWithoutHeader {
        /// Number of routes that reach no header.
        count: u64,
    },
    /// A layout control exists in a store without a schema version.
    #[error(
        "a layout control exists in a store without a schema version; the store is refused unchanged"
    )]
    ControlWithoutSchema,
}
