use super::export_target::ExportTarget;

/// A symbol an image exports.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportedSymbol {
    ordinal: u32,
    name: Option<String>,
    target: ExportTarget,
}

#[bon::bon]
impl ExportedSymbol {
    /// The symbol with `ordinal`, the `name` it has if any, standing for `target`.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(ordinal: u32, name: Option<String>, target: ExportTarget) -> Self {
        Self {
            ordinal,
            name,
            target,
        }
    }

    /// Ordinal of the symbol: its index in the export address table plus the ordinal base.
    #[must_use]
    pub const fn ordinal(&self) -> u32 {
        self.ordinal
    }

    /// Name of the symbol, `None` for a symbol exported by ordinal only.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// What the symbol stands for.
    #[must_use]
    pub const fn target(&self) -> &ExportTarget {
        &self.target
    }
}
