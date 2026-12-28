//! Stage address source validation through the document entrance: canonical tagged form only.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::StageAddress;
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;

fn project_stage(text: &str) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(text.as_bytes(), &memory).map_err(|error| format!("{error:?}"))?;
    let outcome =
        document.with_model::<StageAddress, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert_eq!(memory.retained_bytes(), 0);
    outcome.map_err(|error| format!("{error:?}"))
}

#[test]
fn canonical_runtime_and_file_stage_addresses_project_completely() {
    assert_eq!(
        project_stage(r#"{"stage":"runtime_image","address":"4194304"}"#).unwrap(),
        Projection::Completed
    );
    assert_eq!(
        project_stage(r#"{"stage":"file_image","address":"12"}"#).unwrap(),
        Projection::Completed
    );
}

#[test]
fn a_leading_zero_address_is_refused() {
    assert!(project_stage(r#"{"stage":"file_image","address":"012"}"#).is_err());
}

#[test]
fn an_unknown_stage_is_refused() {
    assert!(project_stage(r#"{"stage":"overlay","address":"0"}"#).is_err());
}
