//! Full native report persistence preserves graph and compiler evidence.

mod support;

use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{
    import_thunk_image, msvc_exceptions_image, msvc_object_tables_image, msvc_rtti_image,
    small_image, switch_image,
};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_pass_host::{Pass, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::RecursiveAnalysis;

#[test]
fn native_report_round_trip_preserves_every_recovered_collection() {
    let bounds = ResourceBounds::default();
    let mut collections_seen = [false; 6];
    for bytes in [
        small_image(),
        import_thunk_image(),
        switch_image(),
        msvc_rtti_image(),
        msvc_object_tables_image(),
        msvc_exceptions_image(),
    ] {
        let image = ObjectLoader.load(&bytes, &bounds).unwrap();
        let pass = RecursiveAnalysis::builder()
            .identity(PassIdentity::built_in("serialization-test").unwrap())
            .decoder(&IcedDecoder)
            .msvc_metadata(&PeliteMsvcMetadata)
            .image(&image)
            .bytes(&bytes)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
        let report = pass
            .run(&context)
            .unwrap()
            .continue_value()
            .expect("analysis completed");
        support::assert_native_report_round_trip(&report).unwrap();
        assert_ne!(report.functions.len(), 0);
        assert_ne!(report.references.len(), 0);
        for (seen, present) in collections_seen.iter_mut().zip([
            !report.function_property_reads.is_empty(),
            !report.jump_tables.is_empty(),
            !report.classes.is_empty(),
            !report.virtual_tables.is_empty(),
            !report.exception_functions.is_empty(),
            report
                .functions
                .iter()
                .any(|function| function.thunk.is_some()),
        ]) {
            *seen |= present;
        }
    }
    assert!(collections_seen.into_iter().all(|seen| seen));
}
