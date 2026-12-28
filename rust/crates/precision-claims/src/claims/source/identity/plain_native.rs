use std::ops::ControlFlow;

use precision_wire_model::{ProjectionError, SourcePosition};

use crate::{
    ClaimId, Element, FactComponent, FactKey, FactKind, ImageAnchor, StoredClaimIdentityInputs,
    StoredNativeValue,
    claims::{
        IdHasher,
        content_identity::{ContentIdentity, content_id_in_frame},
    },
};

use super::{
    super::error::ContentProjectionError,
    StoredClaimIdentityText, StoredClaimTextLeaf,
    attribution_replay::{append_inert_plain_attribution, plain_attribution_workspace},
    content::{hash_absent_detail, native_value_workspace},
    in_admitted_identity_scratch,
    value::append_admitted_native_value,
};

#[derive(Debug, thiserror::Error)]
pub(super) enum PlainProofError {
    #[error(transparent)]
    Projection(#[from] ProjectionError),
    #[error("checked plain identity input is unavailable")]
    Unavailable,
}

impl From<PlainProofError> for ContentProjectionError {
    fn from(error: PlainProofError) -> Self {
        match error {
            PlainProofError::Projection(source) => source.into(),
            PlainProofError::Unavailable => Self::UnreportedTypedFailure,
        }
    }
}

/// Borrows a single complete declaration, with no pending node or replay.
struct PlainNativeIdentity<'source, 'proof, Check> {
    inputs: &'proof StoredClaimIdentityInputs,
    native: &'proof StoredNativeValue<'proof>,
    text: &'proof dyn StoredClaimIdentityText<'source>,
    check: &'proof Check,
}

pub(in crate::claims) fn proved_plain_native_identity_workspace(
    native: &StoredNativeValue<'_>,
    text_scan: usize,
) -> usize {
    type Identity<'a> = PlainNativeIdentity<'a, 'a, ()>;
    let producer =
        text_scan + size_of::<([StoredClaimTextLeaf; 2], Option<(SourcePosition, &str)>)>();
    let anchored = size_of::<(ImageAnchor, Result<ControlFlow<()>, PlainProofError>)>();
    let fact = size_of::<(Element, FactKind, Option<FactComponent>)>();
    let delivered = size_of::<Result<ControlFlow<(), ClaimId>, PlainProofError>>();
    let stage = native_value_workspace(native)
        .max(plain_attribution_workspace(text_scan))
        .max(producer)
        .max(fact)
        .max(anchored)
        .max(delivered);
    // The thin checkpoint closure only borrows the original source scope.
    size_of::<Identity<'_>>()
        + size_of::<IdHasher>()
        + size_of::<(&Identity<'_>, &mut IdHasher, &())>()
        + stage
}

pub(in crate::claims) fn identity_from_plain_native(
    inputs: &StoredClaimIdentityInputs,
    native: &StoredNativeValue<'_>,
    text: &dyn StoredClaimIdentityText<'_>,
    check: impl Fn(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
) -> Result<ControlFlow<(), ClaimId>, ContentProjectionError> {
    if !text.has_proved_plain_extents() || !inputs.accepts_proved_native_identity(native, text) {
        return Err(ContentProjectionError::UnreportedTypedFailure);
    }
    if check(None)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    in_admitted_identity_scratch(|| {
        if check(None)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        content_id_in_frame(&PlainNativeIdentity {
            inputs,
            native,
            text,
            check: &check,
        })
    })
    .map_err(Into::into)
}

impl<Check> ContentIdentity for PlainNativeIdentity<'_, '_, Check>
where
    Check: Fn(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
{
    type Error = PlainProofError;
    type Stop = ();

    fn with_frame(
        &self,
        hash: impl FnOnce() -> Result<ControlFlow<(), ClaimId>, Self::Error>,
    ) -> Result<ControlFlow<(), ClaimId>, Self::Error> {
        in_admitted_identity_scratch(hash)
    }

    fn append_fact(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        let value = self.inputs.facts.value;
        hasher.fact_coordinates(self.inputs.element(), value.kind, value.component);
        Ok(ControlFlow::Continue(()))
    }

    fn append_value(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        Ok(append_admitted_native_value(
            self.native,
            hasher,
            self.check,
        )?)
    }

    fn append_source_class(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        Ok((self.check)(None)?.map_continue(|()| hasher.text(self.inputs.facts.class.name())))
    }

    fn append_producer(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        for field in [
            StoredClaimTextLeaf::ProducerName,
            StoredClaimTextLeaf::ProducerVersion,
        ] {
            let (position, text) = self.text.leaf(field).ok_or(PlainProofError::Unavailable)?;
            if (self.check)(Some(position))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            hasher.text(text);
            if (self.check)(Some(position))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn append_attribution(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        let metadata = self
            .inputs
            .facts
            .attribution
            .ok_or(PlainProofError::Unavailable)?;
        append_inert_plain_attribution(hasher, metadata, self.text, self.check)
    }

    fn append_evidence(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        let evidence = self
            .inputs
            .facts
            .evidence
            .ok_or(PlainProofError::Unavailable)?;
        Ok((self.check)(None)?.map_continue(|()| hasher.text(evidence.name())))
    }

    fn append_detail(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if (self.check)(None)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hash_absent_detail(hasher)
    }

    fn append_dependencies(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        in_admitted_identity_scratch(|| {
            if (self.check)(None)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let Ok(ControlFlow::Continue(())) =
                hasher.elements_from(std::iter::empty::<FactKey>(), |hasher, key| {
                    hasher.fact_key(&key);
                });
            Ok(ControlFlow::Continue(()))
        })
    }

    fn append_anchor(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if self.inputs.omits_anchor() {
            return Ok(ControlFlow::Continue(()));
        }
        in_admitted_identity_scratch(|| {
            if (self.check)(None)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Some(anchor) = self.inputs.anchor.as_ref() {
                hasher.image_anchor(*anchor);
            }
            Ok(ControlFlow::Continue(()))
        })
    }

    fn append_decision(&self, _: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        Ok((self.check)(None)?)
    }
}
