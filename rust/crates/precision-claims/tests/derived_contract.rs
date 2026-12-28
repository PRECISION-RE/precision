//! Complete deterministic read certificates across construction and persistence.

use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{FactKind, ReadCertificate, ReadObservation, ReadSelector};

fn policy_read(content: &[u8]) -> ReadObservation {
    ReadObservation::builder()
        .selector(ReadSelector::Policy)
        .witness(InputIdentity::of_content(content))
        .build()
}

#[test]
fn read_order_and_repetition_preserve_every_distinct_witness() {
    let first = policy_read(b"first examined outcome");
    let second = policy_read(b"second examined outcome");
    let forward = ReadCertificate::new(vec![first.clone(), second.clone(), first.clone()]);
    let reverse = ReadCertificate::new(vec![second, first]);
    assert_eq!(forward, reverse);
    assert_eq!(forward.observations().len(), 2);
    assert_eq!(
        serde_json::to_vec(&forward).unwrap(),
        serde_json::to_vec(&reverse).unwrap()
    );
}

#[test]
fn persisted_read_order_uses_the_same_canonical_identity() {
    let first = policy_read(b"first examined outcome");
    let second = policy_read(b"second examined outcome");
    let wire = serde_json::to_vec(&vec![first.clone(), second.clone(), first.clone()]).unwrap();
    let decoded = serde_json::from_slice::<ReadCertificate>(&wire).unwrap();
    assert_eq!(decoded, ReadCertificate::new(vec![second, first]));
}

#[test]
fn complete_unmapped_reads_are_not_clipped_to_the_former_claim_ceiling() {
    let input = InputIdentity::of_content(b"actual input");
    let mapping = InputIdentity::of_content(b"actual mapping");
    let observations = (0..300_u64)
        .map(|address| {
            ReadObservation::builder()
                .selector(ReadSelector::Unmapped {
                    input,
                    address: VirtualAddress::new(address),
                    mapping,
                    kind: FactKind::NoReturn,
                })
                .witness(InputIdentity::of_content(&address.to_be_bytes()))
                .build()
        })
        .collect();
    let certificate = ReadCertificate::new(observations);
    assert_eq!(certificate.observations().len(), 300);
    let stored = serde_json::to_vec(&certificate).unwrap();
    assert_eq!(
        serde_json::from_slice::<ReadCertificate>(&stored).unwrap(),
        certificate
    );
}
