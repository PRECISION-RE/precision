//! SEH4 scope fields from the original compiler-bound Windows corpus.

use precision_binary_model::VirtualAddress;
use precision_fixtures::GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{MsvcMetadata, Seh4ScopeRequest};
use precision_msvc_pelite::{PeliteMsvcMetadata, recover_seh4_scope_table};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

#[test]
#[ignore = "requires the pinned generated MSVC Windows corpus"]
fn original_crt_scope_table_preserves_filter_handler_and_cookie_evidence() {
    let root = std::env::var_os(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE).unwrap();
    let path = std::path::PathBuf::from(root).join("generated/msvc-14.50.35717-x86/flow_debug.exe");
    let bytes = std::fs::read(path).unwrap();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    assert_eq!(
        image.identity().to_string(),
        "d1e901dbb7312f758e92d0faa47d25b7ddd0bcce57dc1425bfea89126f53552e"
    );
    let context = precision_fixtures::checked_pass_context(
        &bounds,
        PeliteMsvcMetadata.resource_declarations(),
    );
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_37a8))
        .observed_states(&[0])
        .build();
    let table =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(
        PeliteMsvcMetadata
            .recover_seh4(&image, &bytes, &request, &mut PassBudget::new(&context))
            .unwrap(),
        Some(table.clone())
    );
    assert_eq!(table.cookies.gs_cookie, -2);
    assert_eq!(table.cookies.gs_cookie_xor, 0);
    assert_eq!(table.cookies.eh_cookie, -72);
    assert_eq!(table.cookies.eh_cookie_xor, 0);
    assert_eq!(table.records.len(), 1);
    let record = table.records.first().unwrap();
    assert_eq!(record.index, 0);
    assert_eq!(record.enclosing_level, -2);
    assert_eq!(record.filter, Some(VirtualAddress::new(0x0040_1d56)));
    assert_eq!(record.handler, Some(VirtualAddress::new(0x0040_1d7d)));
}
