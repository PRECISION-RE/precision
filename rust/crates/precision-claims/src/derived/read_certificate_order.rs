use crate::ReadObservation;

/// Orders and deduplicates observations while preserving the caller's first stop.
#[expect(
    clippy::indexing_slicing,
    reason = "the distinct prefix never passes the observation being read"
)]
pub(super) fn order<E>(
    mut observations: Vec<ReadObservation>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Vec<ReadObservation>, E> {
    checkpoint()?;
    let length = observations.len();
    for root in (0..length / 2).rev() {
        sift(&mut observations, root, length, checkpoint)?;
    }
    for end in (1..length).rev() {
        checkpoint()?;
        observations.swap(0, end);
        sift(&mut observations, 0, end, checkpoint)?;
    }
    let mut unique = usize::from(length != 0);
    for index in 1..length {
        checkpoint()?;
        if observations[unique - 1] != observations[index] {
            observations.swap(unique, index);
            unique += 1;
        }
    }
    observations.truncate(unique);
    checkpoint()?;
    Ok(observations)
}

#[expect(
    clippy::indexing_slicing,
    reason = "the root and its children lie below the end of the heap"
)]
fn sift<E>(
    observations: &mut [ReadObservation],
    mut root: usize,
    end: usize,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    while root < end / 2 {
        let left = root * 2 + 1;
        let right = left + 1;
        let mut largest = left;
        if right < end {
            checkpoint()?;
            if observations[left] < observations[right] {
                largest = right;
            }
        }
        checkpoint()?;
        if observations[root] >= observations[largest] {
            break;
        }
        observations.swap(root, largest);
        root = largest;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};

    use crate::{
        Element, FactKey, FactKind, NamespaceId, ReadCertificate, ReadObservation, ReadSelector,
    };

    fn observations() -> Vec<ReadObservation> {
        let input = InputIdentity::of_content(b"read-input");
        let namespace = NamespaceId::new(InputIdentity::of_content(b"read-upstream"));
        let selectors = [
            ReadSelector::Policy,
            ReadSelector::Selection,
            ReadSelector::Upstream { namespace },
            ReadSelector::Unmapped {
                input,
                address: VirtualAddress::new(17),
                mapping: input,
                kind: FactKind::NoReturn,
            },
            ReadSelector::Enumeration {
                input: None,
                stage: None,
                kind: FactKind::Name,
            },
            ReadSelector::Fact {
                fact: FactKey::builder()
                    .element(Element::new(
                        input,
                        StageAddress::FileImage(FileOffset::new(3)),
                    ))
                    .kind(FactKind::NoReturn)
                    .build(),
            },
        ];
        let mut values: Vec<_> = selectors
            .into_iter()
            .map(|selector| {
                ReadObservation::builder()
                    .selector(selector)
                    .witness(InputIdentity::of_content(b"witness-a"))
                    .build()
            })
            .collect();
        values.push(
            ReadObservation::builder()
                .selector(ReadSelector::Selection)
                .witness(InputIdentity::of_content(b"witness-b"))
                .build(),
        );
        values.push(values[1].clone());
        values
    }

    #[test]
    fn checkpointed_order_matches_the_semantic_reference_and_retains_conflicts() {
        let input = observations();
        let mut expected = input.clone();
        expected.sort_by(|left, right| {
            left.selector()
                .cmp(right.selector())
                .then_with(|| left.witness().cmp(&right.witness()))
        });
        expected.dedup();
        let mut calls = 0;
        let actual = ReadCertificate::new_with_checkpoint(input, || {
            calls += 1;
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
        assert_eq!(actual.observations(), expected);
        assert_eq!(
            actual
                .observations()
                .iter()
                .filter(|item| matches!(item.selector(), ReadSelector::Selection))
                .count(),
            2
        );
        assert!(calls > 0);
    }

    #[test]
    fn every_prefix_and_rotation_matches_the_owned_semantic_order() {
        let sample = observations();
        for length in 0..=sample.len() {
            for rotation in 0..length.max(1) {
                let mut input = sample[..length].to_vec();
                if length > 0 {
                    input.rotate_left(rotation);
                }
                let mut expected = input.clone();
                expected.sort_by(|left, right| {
                    left.selector()
                        .cmp(right.selector())
                        .then_with(|| left.witness().cmp(&right.witness()))
                });
                expected.dedup();
                let actual = ReadCertificate::new_with_checkpoint(input, || {
                    Ok::<_, std::convert::Infallible>(())
                })
                .unwrap();
                assert_eq!(actual.observations(), expected);
            }
        }
    }

    #[test]
    fn first_checkpoint_refusal_stops_ordering_without_returning_a_certificate() {
        let mut calls = 0;
        let result = ReadCertificate::new_with_checkpoint(observations(), || {
            calls += 1;
            if calls == 5 { Err(23) } else { Ok(()) }
        });
        assert!(matches!(result, Err(23)));
        assert_eq!(calls, 5);
        assert!(matches!(
            ReadCertificate::new_with_checkpoint(Vec::new(), || Err::<(), _>(29)),
            Err(29)
        ));
    }
}
