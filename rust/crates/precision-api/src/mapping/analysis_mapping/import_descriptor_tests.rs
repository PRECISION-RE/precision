use super::AnalysisMapping;
use precision_binary_model::{AddressRange, VirtualAddress};
use precision_fixtures::survives;
use precision_loader::ImportedModule;

#[test]
fn descriptor_extent_absence_zero_and_full_width_presence_survive_both_codecs() {
    for extent in [
        None,
        Some((0, 20)),
        Some((u64::MAX - 20, 20)),
        Some((u64::MAX, 0)),
    ] {
        let module = ImportedModule::builder()
            .name("fixture.dll".to_owned())
            .symbols(Vec::new())
            .maybe_descriptor_range(extent.map(|(start, length)| {
                AddressRange::builder()
                    .start(VirtualAddress::new(start))
                    .length(length)
                    .build()
                    .unwrap()
            }))
            .build();
        let projected = AnalysisMapping::imported_module(&module);
        assert_eq!(projected.descriptor_address, extent.map(|(start, _)| start));
        assert_eq!(
            projected.descriptor_length,
            extent.map(|(_, length)| length)
        );
        survives(&projected);
    }
}
