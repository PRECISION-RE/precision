//! Every listing the server offers states which of its lists holds its items.

use std::collections::BTreeSet;

use precision_api::{page_item_members, page_items_member};
use precision_contract_projection::SchemaProjector;
use serde_json::json;

use crate::support::{model, registry};

#[test]
fn every_paged_operation_states_the_list_of_its_items() {
    let model = model();
    let projector = SchemaProjector::new(&model);
    let mut answered = BTreeSet::new();
    for operation in registry().operations().iter().filter(|each| each.paged()) {
        let response = operation.response();
        let member = page_items_member(response)
            .unwrap_or_else(|| panic!("{response} states no list of its items"));
        let schema = projector.message_schema(response).unwrap();
        assert_eq!(
            schema["properties"][member]["type"],
            json!("array"),
            "{response}: {member} is not a list of the response"
        );
        assert_ne!(member, "refusals", "{response}");
        answered.insert(response.to_owned());
    }
    let stated: BTreeSet<String> = page_item_members()
        .iter()
        .map(|&(response, _)| response.to_owned())
        .collect();
    assert_eq!(answered, stated, "a listing without an operation");
}
