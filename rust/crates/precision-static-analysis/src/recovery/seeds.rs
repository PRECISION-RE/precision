use crate::graph::{SeedEvidence, SeedOrigin};
use precision_binary_model::VirtualAddress;
use precision_loader::{ExportTarget, LoadedImage};
use precision_pass_host::PassBudget;
use precision_pass_host::PassStop;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Seeds = BTreeMap<VirtualAddress, BTreeSet<SeedEvidence>>;

/// Allocate a deduplicated entry set only after charging its complete storage.
pub(super) fn entry_addresses(
    seeds: &Seeds,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    budget.queue(seeds.len())?;
    for _ in seeds.keys() {
        budget.charge::<VirtualAddress>(0)?;
    }
    Ok(seeds.keys().copied().collect())
}

/// All image-declared entries plus explicit caller entries.
pub(super) fn collect(
    image: &LoadedImage,
    bytes: &[u8],
    additional: &[VirtualAddress],
    budget: &mut PassBudget<'_>,
) -> Result<Seeds, PassStop> {
    let mut seeds = BTreeMap::new();
    if let Some(entry) = image
        .entry_point()
        .and_then(|entry| VirtualAddress::from_relative(image.image_base(), entry).ok())
    {
        insert(&mut seeds, entry, SeedOrigin::EntryPoint, None, budget)?;
    }
    if let Some(exports) = image.exports() {
        for symbol in exports.symbols() {
            if let ExportTarget::Address(address) = symbol.target()
                && image.executable_bytes_at(bytes, *address).is_some()
            {
                insert(&mut seeds, *address, SeedOrigin::Export, None, budget)?;
            }
        }
    }
    if let Some(tls) = image.tls() {
        for address in tls.callbacks() {
            insert(&mut seeds, *address, SeedOrigin::TlsCallback, None, budget)?;
        }
    }
    if let Some(table) = image
        .load_configuration()
        .and_then(|config| config.safe_seh_table())
    {
        for handler in table.handlers() {
            if let Ok(address) = VirtualAddress::from_relative(image.image_base(), *handler) {
                insert(&mut seeds, address, SeedOrigin::SafeSeh, None, budget)?;
            }
        }
    }
    for address in additional {
        insert(&mut seeds, *address, SeedOrigin::User, None, budget)?;
    }
    Ok(seeds)
}

pub(super) fn insert(
    seeds: &mut Seeds,
    address: VirtualAddress,
    origin: SeedOrigin,
    source: Option<VirtualAddress>,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    let evidence = SeedEvidence::builder()
        .origin(origin)
        .maybe_source(source)
        .build();
    if !seeds
        .get(&address)
        .is_some_and(|origins| origins.contains(&evidence))
    {
        budget.charge::<SeedEvidence>(0)?;
        seeds.entry(address).or_default().insert(evidence);
    }
    Ok(())
}
