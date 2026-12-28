use std::{num::NonZeroU16, ops::ControlFlow};

use precision_attribution::{AuthorKind, ClientKind, ModelKind};
use precision_bounded_text::TextKind;
use precision_claims::{
    EvidenceDetailKind, ProducerNameKind, ProducerVersionKind, StoredClaimIdentityText,
    StoredClaimTextLeaf, StoredTextReplayFailure, SymbolNameKind,
};
use precision_wire_model::{SourceContext, SourcePosition, WireText};

use super::{CheckedName, CheckedProducer, ClaimTextPaths, ValidatedAttribution};
use crate::codec::source::ProvedTextReplay;

type TextVisitor<'call> =
    dyn FnMut(WireText<'_>) -> Result<ControlFlow<()>, StoredTextReplayFailure> + 'call;

/// Reads the original text directly from the already checked declaration's positions.
pub(super) struct NativeIdentityText<'proof, 'source> {
    pub(super) producer: &'proof CheckedProducer,
    pub(super) attribution: &'proof ValidatedAttribution<'source>,
}

impl NativeIdentityText<'_, '_> {
    pub(super) const fn scan_bytes() -> usize {
        ClaimTextPaths::plain_text_read_bytes()
            + size_of::<&Self>()
            + size_of::<StoredClaimTextLeaf>()
    }

    pub(super) fn has_plain_fields(&self) -> bool {
        self.leaf(StoredClaimTextLeaf::ProducerName).is_some()
            && self.leaf(StoredClaimTextLeaf::ProducerVersion).is_some()
            && self.leaf(StoredClaimTextLeaf::Client).is_some()
            && (self.attribution.author_position().is_none()
                || self.leaf(StoredClaimTextLeaf::Author).is_some())
            && (self.attribution.model_position().is_none()
                || self.leaf(StoredClaimTextLeaf::Model).is_some())
    }

    fn field(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, usize)> {
        Some(match field {
            StoredClaimTextLeaf::ProducerName => {
                (self.producer.name_position(), ProducerNameKind::MAX_BYTES)
            }
            StoredClaimTextLeaf::ProducerVersion => (
                self.producer.version_position(),
                ProducerVersionKind::MAX_BYTES,
            ),
            StoredClaimTextLeaf::Client => {
                (self.attribution.client_position()?, ClientKind::MAX_BYTES)
            }
            StoredClaimTextLeaf::Author => {
                (self.attribution.author_position()?, AuthorKind::MAX_BYTES)
            }
            StoredClaimTextLeaf::Model => {
                (self.attribution.model_position()?, ModelKind::MAX_BYTES)
            }
            StoredClaimTextLeaf::Name | StoredClaimTextLeaf::Detail => return None,
        })
    }
}

/// Exact quoted extents of the eligible immutable native identity leaves.
pub(super) struct PlainNativeIdentityText<'proof, 'source> {
    original: NativeIdentityText<'proof, 'source>,
}

impl<'proof, 'source> PlainNativeIdentityText<'proof, 'source> {
    pub(super) fn checked(original: &NativeIdentityText<'proof, 'source>) -> Option<Self> {
        use StoredClaimTextLeaf::{Author, Client, Model, ProducerName, ProducerVersion};

        let checked = Self {
            original: NativeIdentityText {
                producer: original.producer,
                attribution: original.attribution,
            },
        };
        // Producer spelling also permits canonical escaped text. The direct
        // reader can borrow it only when its proved extent contains no escape.
        for field in [ProducerName, ProducerVersion] {
            let (_, text) = checked.extent(field)?.read()?;
            if text.as_bytes().contains(&b'\\') {
                return None;
            }
        }
        checked.extent(Client)?;
        if (checked.position(Author).is_some() && checked.extent(Author).is_none())
            || (checked.position(Model).is_some() && checked.extent(Model).is_none())
        {
            return None;
        }
        Some(checked)
    }

    pub(super) fn preparation_bytes() -> usize {
        size_of::<Option<Self>>()
            + size_of::<[StoredClaimTextLeaf; 2]>()
            + Self::read_bytes().max(size_of::<(SourcePosition, &str, u8)>())
    }

    pub(super) fn read_bytes() -> usize {
        let selecting = size_of::<(&Self, StoredClaimTextLeaf)>()
            + size_of::<Option<(SourcePosition, Option<NonZeroU16>)>>();
        let ready = size_of::<Option<PlainTextExtent<'_>>>();
        selecting.max(ready).max(PlainTextExtent::read_bytes())
    }

    fn extent(&self, field: StoredClaimTextLeaf) -> Option<PlainTextExtent<'source>> {
        let (position, width) = match field {
            StoredClaimTextLeaf::ProducerName => self.original.producer.identity_text_extent(0)?,
            StoredClaimTextLeaf::ProducerVersion => {
                self.original.producer.identity_text_extent(1)?
            }
            field => {
                let slot = match field {
                    StoredClaimTextLeaf::Client => 0,
                    StoredClaimTextLeaf::Author => 1,
                    StoredClaimTextLeaf::Model => 2,
                    _ => return None,
                };
                let (position, width) = self.original.attribution.identity_text_extent(slot)?;
                (position, width?)
            }
        };
        Some(PlainTextExtent {
            position,
            width,
            document: self.original.attribution.original_source(),
        })
    }
}

impl<'source> StoredClaimIdentityText<'source> for PlainNativeIdentityText<'_, 'source> {
    fn has_proved_plain_extents(&self) -> bool {
        true
    }

    fn leaf(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, &'source str)> {
        self.extent(field)?.read()
    }

    fn position(&self, field: StoredClaimTextLeaf) -> Option<SourcePosition> {
        self.original.position(field)
    }

    fn visit_leaf(
        &self,
        context: &SourceContext<'_>,
        field: StoredClaimTextLeaf,
        _character_workspace: u64,
        visit: &mut TextVisitor<'_>,
    ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure> {
        let Some((position, text)) = self.leaf(field) else {
            return Ok(ControlFlow::Continue(false));
        };
        visit_plain(context, position, text, visit).map(|flow| flow.map_continue(|()| true))
    }
}

impl<'source> StoredClaimIdentityText<'source> for NativeIdentityText<'_, 'source> {
    fn leaf(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, &'source str)> {
        let (position, maximum) = self.field(field)?;
        Some((
            position,
            ClaimTextPaths::plain_text_at(self.attribution.original_source(), position, maximum)?,
        ))
    }

    fn position(&self, field: StoredClaimTextLeaf) -> Option<SourcePosition> {
        self.field(field).map(|(position, _)| position)
    }

    fn visit_leaf(
        &self,
        context: &SourceContext<'_>,
        field: StoredClaimTextLeaf,
        _character_workspace: u64,
        visit: &mut TextVisitor<'_>,
    ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure> {
        let Some((position, text)) = self.leaf(field) else {
            return Ok(ControlFlow::Continue(false));
        };
        visit_plain(context, position, text, visit).map(|flow| flow.map_continue(|()| true))
    }
}

/// Identity leaves of one checked Name declaration, retaining their original spelling and decoder.
pub(super) struct NameIdentityText<'proof, 'source, 'call> {
    pub(super) common: &'call NativeIdentityText<'proof, 'source>,
    pub(super) name: &'call CheckedName<'source>,
    pub(super) detail: Option<SourcePosition>,
    pub(super) replay: Option<&'call ProvedTextReplay<'call, StoredTextReplayFailure>>,
    pub(super) shared_admission: bool,
}

impl NameIdentityText<'_, '_, '_> {
    fn field(&self, field: StoredClaimTextLeaf) -> Option<(SourcePosition, usize)> {
        match field {
            StoredClaimTextLeaf::Name => {
                Some((self.name.identity_position(), SymbolNameKind::MAX_BYTES))
            }
            StoredClaimTextLeaf::Detail => Some((self.detail?, EvidenceDetailKind::MAX_BYTES)),
            _ => self.common.field(field),
        }
    }

    const fn proved_plain_bytes() -> usize {
        plain_extent_bytes()
    }

    pub(super) const fn delivery_bytes(shared_admission: bool) -> usize {
        size_of::<(&mut TextVisitor<'_>, SourcePosition)>()
            + size_of::<Option<&str>>()
            + size_of::<usize>()
            + if shared_admission {
                Self::proved_plain_bytes()
            } else {
                0
            }
    }

    fn proved_plain_field(&self, position: SourcePosition, width: NonZeroU16) -> Option<&str> {
        read_plain_extent(self.common.attribution.original_source(), position, width)
    }

    fn visit_proved_field(
        &self,
        context: &SourceContext<'_>,
        position: SourcePosition,
        width: Option<NonZeroU16>,
        character_workspace: u64,
        visit: &mut TextVisitor<'_>,
    ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure> {
        let plain = match width {
            Some(width) if self.shared_admission => self.proved_plain_field(position, width),
            Some(width) => {
                // An independent source authority still admits the original borrow.
                let original = || Ok(self.proved_plain_field(position, width));
                let completing = size_of::<
                    Result<ControlFlow<(), Option<&str>>, precision_wire_model::ProjectionError>,
                >();
                let after_admission = Self::proved_plain_bytes().max(completing);
                let ControlFlow::Continue(plain) = context
                    .with_local_scratch_phases(
                        size_of_val(&original) as u64,
                        after_admission as u64,
                        original,
                        std::convert::identity,
                    )
                    .map_err(StoredTextReplayFailure::from)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                plain
            }
            None => None,
        };
        let delivered = match (plain, self.replay) {
            (Some(text), _) => visit_plain(context, position, text, visit),
            (None, Some(replay)) => replay(position, None, character_workspace, visit),
            (None, None) => return Ok(ControlFlow::Continue(false)),
        }?;
        Ok(delivered.map_continue(|()| true))
    }
}

impl<'source> StoredClaimIdentityText<'source> for NameIdentityText<'_, 'source, '_> {
    fn leaf(&self, _: StoredClaimTextLeaf) -> Option<(SourcePosition, &'source str)> {
        // Each spelling is delivered under its original source authority.
        None
    }

    fn position(&self, field: StoredClaimTextLeaf) -> Option<SourcePosition> {
        self.field(field).map(|(position, _)| position)
    }

    fn visit_leaf(
        &self,
        context: &SourceContext<'_>,
        field: StoredClaimTextLeaf,
        character_workspace: u64,
        visit: &mut TextVisitor<'_>,
    ) -> Result<ControlFlow<(), bool>, StoredTextReplayFailure> {
        if matches!(field, StoredClaimTextLeaf::Name) {
            let position = self.name.identity_position();
            if let Some(text) = self.name.checked_text() {
                let Some(replay) = self.replay else {
                    return Ok(ControlFlow::Continue(false));
                };
                return replay(position, Some(text), character_workspace, visit)
                    .map(|flow| flow.map_continue(|()| true));
            }
            let Some(text) = self.name.plain_text() else {
                return Ok(ControlFlow::Continue(false));
            };
            let text = if self.shared_admission {
                text
            } else {
                let original = || Ok(text);
                let bytes = size_of_val(&original) + size_of::<&str>();
                let ControlFlow::Continue(text) = context.with_local_scratch(
                    bytes as u64,
                    original,
                    StoredTextReplayFailure::from,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                text
            };
            return visit_plain(context, position, text, visit)
                .map(|flow| flow.map_continue(|()| true));
        }
        let slot = match field {
            StoredClaimTextLeaf::Client => Some(0_u8),
            StoredClaimTextLeaf::Author => Some(1),
            StoredClaimTextLeaf::Model => Some(2),
            _ => None,
        };
        if let Some(slot) = slot {
            let Some((position, width)) = self
                .common
                .attribution
                .identity_text_extent(usize::from(slot))
            else {
                return Ok(ControlFlow::Continue(false));
            };
            return self.visit_proved_field(context, position, width, character_workspace, visit);
        }
        let Some((position, maximum)) = self.field(field) else {
            return Ok(ControlFlow::Continue(false));
        };
        let scan = || {
            Ok(ClaimTextPaths::plain_text_at(
                self.common.attribution.original_source(),
                position,
                maximum,
            ))
        };
        let bytes = (ClaimTextPaths::plain_text_at_bytes()
            + size_of_val(&scan)
            + size_of::<Option<&str>>()) as u64;
        let ControlFlow::Continue(plain) =
            context.with_local_scratch(bytes, scan, StoredTextReplayFailure::from)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let delivered = match (plain, self.replay) {
            (Some(text), _) => visit_plain(context, position, text, visit),
            (None, Some(replay)) => replay(position, None, character_workspace, visit),
            (None, None) => return Ok(ControlFlow::Continue(false)),
        }?;
        Ok(delivered.map_continue(|()| true))
    }
}

const fn plain_extent_bytes() -> usize {
    size_of::<(std::ops::Range<usize>, Result<&str, std::str::Utf8Error>)>()
}

struct PlainTextExtent<'source> {
    document: &'source [u8],
    position: SourcePosition,
    width: NonZeroU16,
}

impl<'source> PlainTextExtent<'source> {
    fn read_bytes() -> usize {
        let slicing = size_of::<(&[u8], SourcePosition, std::ops::Range<usize>)>();
        let decoding = size_of::<(SourcePosition, &[u8], Result<&str, std::str::Utf8Error>)>();
        let delivered = size_of::<Option<(SourcePosition, &str)>>();
        size_of::<Self>().max(slicing).max(decoding).max(delivered)
    }

    fn read(self) -> Option<(SourcePosition, &'source str)> {
        let Self {
            document,
            position,
            width,
        } = self;
        let body = plain_extent_body(document, position, width)?;
        let text = std::str::from_utf8(body).ok()?;
        Some((position, text))
    }
}

fn plain_extent_body(
    document: &[u8],
    position: SourcePosition,
    width: NonZeroU16,
) -> Option<&[u8]> {
    let start = position.value();
    let end = start.checked_add(usize::from(width.get()))?;
    document.get(start + 1..end - 1)
}

fn read_plain_extent(document: &[u8], position: SourcePosition, width: NonZeroU16) -> Option<&str> {
    std::str::from_utf8(plain_extent_body(document, position, width)?).ok()
}

fn visit_plain(
    context: &SourceContext<'_>,
    position: SourcePosition,
    text: &str,
    visit: &mut TextVisitor<'_>,
) -> Result<ControlFlow<()>, StoredTextReplayFailure> {
    if context.checkpoint_at(position)?.is_break() || visit(WireText::Utf8(text))?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(context.checkpoint_at(position)?)
}
