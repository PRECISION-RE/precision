use super::CacheConfiguration;
use precision_binary_model::InputIdentity;
use precision_claims::Producer;
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredMemberLiteral, StoredObjectModel,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

/// Input, exact producer version and analyzer configuration of one derived namespace.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = CacheIdentityView)]
#[wire_source(error = CacheIdentitySourceError)]
pub struct CacheIdentity {
    input: InputIdentity,
    producer: Producer,
    configuration: CacheConfiguration,
}

impl StoredObjectModel<3> for CacheIdentity {
    const MEMBERS: [&'static str; 3] = ["configuration", "input", "producer"];
    const MEMBER_LITERALS: Option<&'static [StoredMemberLiteral; 3]> = Some(&[
        StoredMemberLiteral::SHA256,
        StoredMemberLiteral::SHA256,
        StoredMemberLiteral::object::<Producer, 2>(),
    ]);

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
        index: usize,
        mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        macro_rules! field_error {
            ($projected:expr, $field:ident) => {
                $projected.map_err(|failure| {
                    failure.map_domain(|source| {
                        ObjectModelError::Members(CollectionSourceError::Element {
                            index,
                            source: CacheIdentitySourceError::$field {
                                source: Box::new(ModelProjectionError::Domain { source }),
                            },
                        })
                    })
                })
            };
        }
        if index == 0 {
            let literal_emission = emission.as_mut().map(|(mode, sink)| {
                let sink: &mut dyn EmissionSink = &mut **sink;
                (*mode, sink)
            });
            if let Some(projected) =
                members.project_local_sha256_literal(index, literal_emission)?
            {
                return Ok(Some(projected));
            }
        }
        match index {
            0 => field_error!(
                members.project_field::<CacheConfiguration>(index, emission),
                Field2
            ),
            1 => field_error!(members.project_input_identity(index, emission), Field0),
            2 => field_error!(
                members.project_object::<Producer, 2>(index, emission),
                Field1
            ),
            _ => Ok(None),
        }
    }
}

impl CacheIdentity {
    /// Binary bytes whose analysis produced the namespace.
    #[must_use]
    pub const fn input(&self) -> &InputIdentity {
        &self.input
    }

    /// Full stable analyzer name and exact version.
    #[must_use]
    pub const fn producer(&self) -> &Producer {
        &self.producer
    }

    /// Exact request and provider configuration identity.
    #[must_use]
    pub const fn configuration(&self) -> CacheConfiguration {
        self.configuration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_claims::{ProducerName, ProducerVersion};

    #[test]
    fn namespaces_keep_every_identity_component_and_canonical_bytes() {
        let identity = |input, name: &str, version: &str, configuration: &[u8]| {
            CacheIdentity::builder()
                .input(InputIdentity::of_content(input))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new(name).unwrap())
                        .version(ProducerVersion::new(version).unwrap())
                        .build(),
                )
                .configuration(CacheConfiguration::of(configuration))
                .build()
        };
        let base = identity(b"image-a", "analyzer-a", "1.0.0", b"options-a");
        let bytes = precision_project_format::encode_record(&base).unwrap();
        assert_eq!(
            precision_project_format::decode_record::<CacheIdentity>(&bytes).unwrap(),
            base
        );
        for other in [
            identity(b"image-b", "analyzer-a", "1.0.0", b"options-a"),
            identity(b"image-a", "analyzer-b", "1.0.0", b"options-a"),
            identity(b"image-a", "analyzer-a", "1.0.1", b"options-a"),
            identity(b"image-a", "analyzer-a", "1.0.0", b"options-b"),
        ] {
            assert_ne!(base, other);
            assert_ne!(
                bytes,
                precision_project_format::encode_record(&other).unwrap()
            );
        }
    }
}
