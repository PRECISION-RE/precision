use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::ImageStage;
use precision_claims::{
    FactKind, NativeReturnQuery, NativeReturnQuerySourceError, ReadObservation,
    ReadObservationSourceError, ReadSelector,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{Projection, SourceModel};

use super::element::{element_decoder_workspace_bytes, read_element, read_stage};
use super::fieldwise::stored_members;
use super::member_literal::sha256_literal;
use super::nested::{Emission, Projected, reborrow_emission};
use super::{CanonicalStoredMembers, ModelSourceError, StoredObjectModel};
use crate::codec::{EmissionError, SourceError};

stored_members! {
    ReadObservation, ReadObservationSourceError, 2;
    0: "selector" => project_read_selector => Field0,
    1: "witness" => project_input_identity => Field1,
}

stored_members! {
    NativeReturnQuery, NativeReturnQuerySourceError, 2;
    0: "selector" => project_read_selector => Field0,
    1: "suppressed" => project_suppressed_flag => Field1,
}

const FACT_PREFIX: &[u8] = b"{\"fact\":{\"element\":";
const ENUMERATION_PREFIX: &[u8] = b"{\"input\":";
const SELECTOR_SCRATCH: u64 = (element_decoder_workspace_bytes()
    + size_of::<Option<(ImageStage, &[u8])>>()
    + size_of::<std::slice::Iter<'_, FactKind>>()
    + size_of::<(&[u8], &[u8], &[u8])>()) as u64;

impl<A: ResourceAdmission + ?Sized, const N: usize> CanonicalStoredMembers<'_, '_, '_, '_, A, N> {
    fn project_suppressed_flag(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <bool as SourceModel>::Error> {
        if let Some(projected) =
            self.project_local_literal(index, reborrow_emission(&mut emission), 0, |source| {
                if source.starts_with(b"true") {
                    source.get(..4)
                } else if source.starts_with(b"false") {
                    source.get(..5)
                } else {
                    None
                }
            })?
        {
            return Ok(Some(projected));
        }
        self.project_field::<bool>(index, emission)
    }

    fn project_read_selector(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <ReadSelector as SourceModel>::Error> {
        for literal in [
            br#"{"query":"policy"}"#.as_slice(),
            br#"{"query":"selection"}"#,
        ] {
            if let Some(projected) =
                self.project_object_literal(index, literal, reborrow_emission(&mut emission))?
            {
                return Ok(Some(projected));
            }
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let source = self.document.tail_at(position.value());
        if (source.starts_with(FACT_PREFIX) || source.starts_with(ENUMERATION_PREFIX))
            && let Some(projected) = self.project_local_literal(
                index,
                reborrow_emission(&mut emission),
                SELECTOR_SCRATCH,
                canonical_native_selector,
            )?
        {
            return Ok(Some(projected));
        }
        self.project_object::<ReadSelector, 1>(index, emission)
    }
}

/// Exact canonical native slot or enumeration. Other spellings use the typed model.
fn canonical_native_selector(source: &[u8]) -> Option<&[u8]> {
    let tail = if let Some(fact) = source.strip_prefix(FACT_PREFIX) {
        let (_, rest) = read_element(fact)?;
        let rest = read_fact_kind(rest.strip_prefix(b",\"kind\":")?)?;
        rest.strip_prefix(b"},\"query\":\"fact\"}")?
    } else {
        let input = source.strip_prefix(ENUMERATION_PREFIX)?;
        let rest = input
            .strip_prefix(b"null")
            .or_else(|| input.get(sha256_literal(input)?.len()..))?;
        let rest = read_fact_kind(rest.strip_prefix(b",\"kind\":")?)?;
        let stage = rest.strip_prefix(b",\"query\":\"enumeration\",\"stage\":")?;
        let rest = if let Some(rest) = stage.strip_prefix(b"null") {
            rest
        } else {
            let (_, rest) = read_stage(stage.strip_prefix(b"\"")?)?;
            rest.strip_prefix(b"\"")?
        };
        rest.strip_prefix(b"}")?
    };
    source.get(..source.len() - tail.len())
}

fn read_fact_kind(source: &[u8]) -> Option<&[u8]> {
    let source = source.strip_prefix(b"\"")?;
    FactKind::ALL.iter().find_map(|kind| {
        source
            .strip_prefix(kind.name().as_bytes())?
            .strip_prefix(b"\"")
    })
}

impl StoredObjectModel<1> for ReadSelector {
    const MEMBERS: [&'static str; 1] = ["query"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(unit_query(members).is_some()))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        if index != 0 {
            return Ok(None);
        }
        let query = unit_query(members).ok_or(ModelSourceError::Visitor {
            source: EmissionError::ReplayChanged,
        })?;
        if let Some((_, sink)) = emission {
            sink.accept(query)
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(Projection::Completed))
    }
}

/// Only the two payload-free variants have this complete one-member layout.
fn unit_query<A: ResourceAdmission + ?Sized>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
) -> Option<&'static [u8]> {
    if members.has_text(0, "policy") {
        Some(b"\"policy\"")
    } else if members.has_text(0, "selection") {
        Some(b"\"selection\"")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::{Element, FactComponent, FactKey};
    use precision_types::TypeId;

    use super::*;
    use crate::codec::{encode_identity, encode_record};

    #[test]
    fn native_selector_proof_matches_both_canonical_modes() {
        let input = InputIdentity::of_content(b"stored selectors");
        let elements = [
            Element::new(input, StageAddress::FileImage(FileOffset::new(0))),
            Element::new(
                input,
                StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
            ),
            Element::Type {
                type_id: TypeId::from_digest(*input.digest()),
            },
        ];
        let fact = |element, kind| FactKey::builder().element(element).kind(kind).build();
        let check = |selector: ReadSelector| {
            let record = encode_record(&selector).unwrap();
            assert_eq!(encode_identity(&selector).unwrap(), record);
            assert_eq!(canonical_native_selector(&record), Some(record.as_slice()));
            let mut surrounded = record.clone();
            surrounded.extend_from_slice(b",\"witness\":null}");
            assert_eq!(
                canonical_native_selector(&surrounded),
                Some(record.as_slice())
            );
        };
        for kind in FactKind::ALL {
            for element in elements {
                check(ReadSelector::Fact {
                    fact: fact(element, kind),
                });
            }
            for input in [None, Some(input)] {
                for stage in [
                    None,
                    Some(ImageStage::FileImage),
                    Some(ImageStage::RuntimeImage),
                ] {
                    check(ReadSelector::Enumeration { input, stage, kind });
                }
            }
        }

        let component =
            fact(elements[2], FactKind::DataType).with_component(FactComponent::TypeShape {});
        assert_eq!(
            canonical_native_selector(
                &encode_record(&ReadSelector::Fact { fact: component }).unwrap()
            ),
            None
        );
        for invalid in [
            br#"{"input":null,"kind":"no_ret\u0075rn","query":"enumeration","stage":null}"#.as_slice(),
            br#"{"input":null,"kind":"no_return","query":"enumeration","stage":"invalid"}"#,
            br#"{"input":null,"kind":"no_return","query":"enumeration","stage":null,"extra":false}"#,
        ] {
            assert_eq!(canonical_native_selector(invalid), None);
        }
    }
}
