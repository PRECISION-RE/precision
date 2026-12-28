use precision_loader::Loader;
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_static_analysis::{RecursiveAnalysis, StaticAnalysis, admit_retained_report};
use serde_json::Value;

fn retain_path(record: &Value, path: &[&str]) -> Option<Value> {
    let Some((field, remaining)) = path.split_first() else {
        return Some(record.clone());
    };
    let mut object = record.as_object()?.clone();
    for (name, value) in &mut object {
        if value.is_array() {
            *value = Value::Array(Vec::new());
        }
        if matches!(
            name.as_str(),
            "resolution" | "thunk" | "specification" | "call_graph"
        ) {
            *value = Value::Null;
        }
        if name == "table"
            && let Some(table) = value.as_object_mut()
        {
            for field in table.values_mut().filter(|field| field.is_array()) {
                *field = Value::Array(Vec::new());
            }
        }
    }
    let selected = record.get(field)?;
    let selected = match selected {
        Value::Array(elements) => {
            let element = elements
                .iter()
                .find_map(|element| retain_path(element, remaining))?;
            Value::Array(vec![element])
        }
        Value::Object(_) => retain_path(selected, remaining)?,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return None,
    };
    object.insert((*field).to_owned(), selected);
    Some(Value::Object(object))
}

#[test]
fn every_native_collection_and_nested_collection_participates_in_whole_report_admission() {
    let bounds = ResourceBounds::default();
    let reports: Vec<Value> = super::support::native_images()
        .into_iter()
        .map(|bytes| {
            let image = precision_loader_object::ObjectLoader
                .load(&bytes, &bounds)
                .unwrap();
            let report = RecursiveAnalysis::builder()
                .identity(PassIdentity::built_in("admission-test").unwrap())
                .decoder(&precision_decoder_iced_x86::IcedDecoder)
                .msvc_metadata(&precision_msvc_pelite::PeliteMsvcMetadata)
                .image(&image)
                .bytes(&bytes)
                .minimum_string_characters(3)
                .build()
                .run(&precision_fixtures::checked_pass_context(
                    &bounds,
                    RecursiveAnalysis::resource_declarations_for(Some(
                        &precision_msvc_pelite::PeliteMsvcMetadata,
                    )),
                ))
                .unwrap()
                .continue_value()
                .expect("native analysis must complete");
            serde_json::to_value(report).unwrap()
        })
        .collect();
    let fields = [
        "call_graph",
        "function_property_reads",
        "exception_functions",
        "functions",
        "references",
        "diagnostics",
        "data_references",
        "strings",
        "jump_tables",
        "classes",
        "virtual_tables",
        "metadata_diagnostics",
        "seh_registrations",
        "seh_functions",
        "seh_diagnostics",
    ];
    let nested: &[&[&str]] = &[
        &["call_graph", "functions"],
        &["call_graph", "edges"],
        &["call_graph", "edges", "transfer", "resolution", "path"],
        &["functions", "evidence"],
        &["functions", "blocks"],
        &["functions", "blocks", "successors"],
        &["functions", "thunk", "path"],
        &["references", "resolution", "path"],
        &["strings", "references"],
        &["jump_tables", "entries"],
        &["classes", "bases"],
        &["virtual_tables", "methods"],
        &["virtual_tables", "object_writes"],
        &["exception_functions", "registrations"],
        &["exception_functions", "unwind"],
        &["exception_functions", "tries"],
        &["exception_functions", "tries", "catches"],
        &["exception_functions", "specification", "types"],
        &["seh_functions", "state_writes"],
        &["seh_functions", "handler_calls"],
        &["seh_functions", "table", "observed_states"],
        &["seh_functions", "table", "records"],
        &["seh_diagnostics", "state_writes"],
        &["seh_diagnostics", "handler_calls"],
    ];
    for path in fields
        .iter()
        .map(std::slice::from_ref)
        .chain(nested.iter().copied())
    {
        let retained = reports
            .iter()
            .find_map(|report| retain_path(report, path))
            .unwrap_or_else(|| panic!("fixture must exercise {path:?}"));
        let report: StaticAnalysis = serde_json::from_value(retained).unwrap();
        // Transfer and table fields are inline within their owners.
        let entries = u64::try_from(
            path.iter()
                .filter(|field| !matches!(**field, "transfer" | "table"))
                .count(),
        )
        .unwrap();
        let bounds = ResourceBounds::builder().entry_count(entries).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        assert!(
            matches!(
                admit_retained_report(&report, &[], &context),
                Err(PassStop::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    ..
                }))
            ),
            "missing admission for {path:?}"
        );
    }
}
