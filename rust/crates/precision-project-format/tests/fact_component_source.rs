//! Fact component source: empty struct variants accept exactly their tag and refuse other members.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::FactComponent;
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;

fn project_component(text: &str) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(text.as_bytes(), &memory).map_err(|error| format!("{error:?}"))?;
    let outcome =
        document.with_model::<FactComponent, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert_eq!(memory.retained_bytes(), 0);
    outcome.map_err(|error| format!("{error:?}"))
}

#[test]
fn an_empty_variant_projects_from_its_tag_alone() {
    assert_eq!(
        project_component(r#"{"kind":"stack_cleanup"}"#).unwrap(),
        Projection::Completed
    );
    assert_eq!(
        project_component(r#"{"kind":"type_shape"}"#).unwrap(),
        Projection::Completed
    );
}

#[test]
fn an_empty_variant_refuses_an_extra_member() {
    assert!(project_component(r#"{"kind":"stack_cleanup","extra":1}"#).is_err());
}

#[test]
fn a_field_variant_projects_its_declared_members() {
    assert_eq!(
        project_component(r#"{"kind":"parameter","index":2}"#).unwrap(),
        Projection::Completed
    );
}
