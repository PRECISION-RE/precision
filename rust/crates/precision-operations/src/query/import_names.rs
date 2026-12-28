use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_loader::{ImportKind, LoadedImage};

/// `module!symbol` of every import slot, an ordinal written as `#` and its number.
pub(super) fn import_names(image: &LoadedImage) -> BTreeMap<VirtualAddress, String> {
    image
        .imports()
        .iter()
        .flat_map(|module| {
            module.symbols().iter().map(|symbol| {
                let module = module.name();
                let name = match symbol.kind() {
                    ImportKind::ByName { name, .. } => format!("{module}!{name}"),
                    ImportKind::ByOrdinal(ordinal) => format!("{module}!#{ordinal}"),
                };
                (symbol.slot(), name)
            })
        })
        .collect()
}
