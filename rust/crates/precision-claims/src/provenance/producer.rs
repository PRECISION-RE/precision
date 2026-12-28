use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::producer_name::ProducerName;
use super::producer_version::ProducerVersion;

/// What produced a claim: a named pass, importer, plugin or surface, at a version.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = ProducerView)]
#[wire_source(error = ProducerSourceError, constructed, borrowed, buffered_error = ProducerBufferedSourceError)]
pub struct Producer {
    name: ProducerName,
    version: ProducerVersion,
}

#[bon::bon]
impl Producer {
    /// Producer `name` at `version`.
    #[must_use]
    #[builder(finish_fn = build)]
    pub const fn new(name: ProducerName, version: ProducerVersion) -> Self {
        Self { name, version }
    }

    /// Name of the producer.
    #[must_use]
    pub const fn name(&self) -> &ProducerName {
        &self.name
    }

    /// Version of the producer.
    #[must_use]
    pub const fn version(&self) -> &ProducerVersion {
        &self.version
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use precision_wire_model::{WireNode, WireText, project};

    use super::{Producer, ProducerName, ProducerVersion};

    #[test]
    fn declared_producer_view_matches_the_real_serde_fields_and_borrows_original_text() {
        let producer = Producer::builder()
            .name(ProducerName::new("native-é").unwrap())
            .version(ProducerVersion::new("1.2.3").unwrap())
            .build();
        let expected = serde_json::to_value(&producer).unwrap();
        let view = producer.wire_view();
        let projected = project(&view, &mut |node| {
            let WireNode::Object(object) = node else {
                panic!("producer wire shape is an object")
            };
            let mut fields = Vec::new();
            assert_eq!(
                object.visit_members(&mut |name, node| {
                    let WireText::Utf8(name) = name else {
                        panic!("declared names are UTF-8")
                    };
                    let WireNode::Text(WireText::Utf8(value)) = node else {
                        panic!("producer fields are text")
                    };
                    assert_eq!(expected[name].as_str(), Some(value));
                    let original = match name {
                        "name" => producer.name().as_str(),
                        "version" => producer.version().as_str(),
                        _ => panic!("undeclared producer field"),
                    };
                    assert!(std::ptr::eq(value.as_ptr(), original.as_ptr()));
                    fields.push(name.to_owned());
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(fields, ["name", "version"]);
            let mut visits = 0;
            assert_eq!(
                object.visit_members(&mut |_, _| {
                    visits += 1;
                    ControlFlow::Break(())
                }),
                ControlFlow::Break(())
            );
            assert_eq!(visits, 1);
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
    }
}
