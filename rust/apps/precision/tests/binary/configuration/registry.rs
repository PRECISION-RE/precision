use std::fmt::Write as _;

use precision_resource_bounds::{IntoEnumIterator as _, ResourceBound};

use crate::support::{BinaryProject, DaemonProcess};

#[test]
fn every_registered_bound_resolves_each_layer_and_reports_the_effective_capacity() {
    let project = BinaryProject::new();
    let mut file = String::new();
    for bound in ResourceBound::iter() {
        writeln!(&mut file, "{} = 1000000", bound.name()).expect("String formatting is infallible");
    }
    project.write_configuration(&file);
    let environment: Vec<_> = ResourceBound::iter()
        .map(|bound| {
            (
                format!(
                    "PRECISION_{}",
                    bound.name().replace('-', "_").to_uppercase()
                ),
                "1000001".to_owned(),
            )
        })
        .collect();
    let variables: Vec<_> = environment
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let arguments: Vec<_> = ResourceBound::iter()
        .flat_map(|bound| [format!("--{}", bound.name()), "1000002".to_owned()])
        .collect();
    let flags: Vec<_> = arguments.iter().map(String::as_str).collect();
    for (extra, variables, origin, value) in [
        (&[][..], &[][..], "file", "1000000"),
        (&[][..], &variables[..], "environment", "1000001"),
        (&flags[..], &variables[..], "command line", "1000002"),
    ] {
        let daemon = DaemonProcess::start_with_environment(&project, extra, variables);
        let line = daemon.startup_line();
        for bound in ResourceBound::iter() {
            let expected = format!(
                "{}: {origin} [limit={value} {}]",
                bound.name(),
                bound.unit()
            );
            assert!(line.contains(&expected), "missing {expected}: {line}");
        }
    }
}
