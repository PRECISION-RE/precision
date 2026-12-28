#![expect(
    clippy::similar_names,
    reason = "`content` names the claim content and `context` the source context"
)]

use std::ops::ControlFlow;

use precision_attribution::AttributionField;
use precision_binary_model::{StageAddress, StageRange};
use precision_wire_model::{
    ProjectionError, SourceContext, SourceNode, SourceObject, checked_workspace_size,
    projection_checkpoint,
};

use crate::claims::{
    IdHasher,
    content_identity::{ContentIdentity, content_id, content_id_in_frame},
};
use crate::{
    ClaimId, ConflictId, ConflictMember, Element, EvidenceClass, FactComponent, FactKey, FactKind,
    ImageAnchor, NameRole, PrototypeAssertion, SourceClass, StoredAttributionIdentity,
    StoredNativeSequence, StoredNativeValue,
};

use super::super::{
    content_fields, decision_fields,
    error::ContentProjectionError,
    field::{
        consume_fixed_field, read_field, read_optional_field, with_field_result,
        with_optional_field, with_present_field,
    },
    value_scope::{read_convention_scope, read_type_scope, read_value_kind},
};
use super::{
    attribution::append_attribution,
    attribution_replay::{
        append_checked_attribution, append_plain_attribution, append_verified_attribution,
        proved_attribution_workspace,
    },
    elements::SourceIdentityElements,
    in_admitted_identity_scratch,
    member_replay::{replay_member, replay_text_member},
    stored_text::{StoredClaimIdentityText, StoredClaimTextLeaf},
    text::{consume_text_node, hash_proved_text, hash_text, hash_text_pair, with_text},
    value::{append_native_value, append_value, append_verified_name},
    with_identity_scratch,
};

/// An accepted anchor's role in the Claim identity.
#[derive(Clone, Copy)]
pub(in crate::claims::source) enum IdentityAnchor<'facts> {
    Inferred,
    Absent,
    Explicit(&'facts ImageAnchor),
}

/// Fact coordinates already established by the semantic validation of an immutable value.
#[derive(Debug, Clone, Copy)]
pub(in crate::claims::source) struct ValueIdentity {
    pub(in crate::claims::source) kind: FactKind,
    pub(in crate::claims::source) component: Option<FactComponent>,
    pub(in crate::claims::source) name_role: Option<NameRole>,
}

impl ValueIdentity {
    /// These components are not needed for semantic validation and remain deferred until hashing.
    fn needs_component(&self) -> bool {
        matches!(self.kind, FactKind::CallingConvention | FactKind::Prototype)
    }
}

/// Facts retained from semantic validation of the same immutable Content.
#[derive(Debug, Clone, Copy)]
pub(in crate::claims::source) struct IdentityFacts {
    pub(in crate::claims::source) value: ValueIdentity,
    pub(in crate::claims::source) class: SourceClass,
    /// The declaration may have validated evidence without retaining its value.
    pub(in crate::claims::source) evidence: Option<EvidenceClass>,
    pub(in crate::claims::source) attribution: Option<StoredAttributionIdentity>,
    pub(in crate::claims::source) detail_present: Option<bool>,
    pub(in crate::claims::source) dependencies_empty: bool,
    pub(in crate::claims::source) decision_present: bool,
}

impl<'facts> IdentityAnchor<'facts> {
    pub(in crate::claims::source) fn new(
        anchor: Option<&'facts ImageAnchor>,
        omitted: bool,
    ) -> Self {
        if omitted {
            Self::Inferred
        } else {
            anchor.map_or(Self::Absent, Self::Explicit)
        }
    }
}

/// Fixed identity facts and source authority retained only during one content hash.
struct SourceContentIdentity<'source, 'account, 'facts> {
    context: &'facts SourceContext<'account>,
    source: IdentitySource<'source, 'facts>,
    anchor: IdentityAnchor<'facts>,
    checked: Option<&'facts IdentityFacts>,
    native: Option<&'facts StoredNativeValue<'facts>>,
}

#[derive(Clone, Copy)]
enum IdentitySource<'source, 'facts> {
    Node {
        node: &'facts SourceNode<'source>,
        fact: &'facts FactKey,
    },
    Proved {
        text: &'facts dyn StoredClaimIdentityText<'source>,
        element: &'facts Element,
        admitted: bool,
    },
}

impl<'source> IdentitySource<'source, '_> {
    fn node(self) -> Result<SourceNode<'source>, ContentProjectionError> {
        match self {
            Self::Node { node, .. } => Ok(*node),
            Self::Proved { .. } => Err(ContentProjectionError::UnreportedTypedFailure),
        }
    }

    fn has_admitted_scratch(self) -> bool {
        matches!(self, Self::Proved { admitted: true, .. })
    }
}

impl SourceContentIdentity<'_, '_, '_> {
    fn with_scratch<T>(
        &self,
        bytes: u64,
        read: impl FnOnce() -> Result<ControlFlow<(), T>, ContentProjectionError>,
    ) -> Result<ControlFlow<(), T>, ContentProjectionError> {
        if self.source.has_admitted_scratch() {
            in_admitted_identity_scratch(read)
        } else {
            with_identity_scratch(self.context, bytes, read)
        }
    }
}

pub(in crate::claims) fn proved_native_identity_workspace(
    native: Option<&StoredNativeValue<'_>>,
    text_scan: usize,
    shares_live_admission: bool,
) -> usize {
    if !shares_live_admission {
        return text_scan;
    }
    proved_identity_workspace_for(native, proved_attribution_workspace(text_scan))
}

pub(super) fn native_value_workspace(native: &StoredNativeValue<'_>) -> usize {
    match native {
        StoredNativeValue::CallTargets(..) | StoredNativeValue::SwitchTargets(..) => {
            StoredNativeSequence::<StageAddress>::identity_cursor_bytes()
        }
        StoredNativeValue::Body(_) => StoredNativeSequence::<StageRange>::identity_cursor_bytes(),
        StoredNativeValue::Return(_) | StoredNativeValue::Reference(_) => 0,
        StoredNativeValue::PlainComment(..) => size_of::<(
            &str,
            precision_wire_model::SourcePosition,
            Result<ControlFlow<()>, ProjectionError>,
        )>(),
    }
}

fn proved_identity_workspace_for(
    native: Option<&StoredNativeValue<'_>>,
    attribution: usize,
) -> usize {
    let value = native.map_or_else(
        || size_of::<NameRole>() + super::text::proved_text_workspace(),
        native_value_workspace,
    );
    let stage = value
        .max(attribution)
        .max(size_of::<(
            ImageAnchor,
            Result<ControlFlow<()>, ContentProjectionError>,
        )>())
        .max(size_of::<
            Result<ControlFlow<(), ClaimId>, ContentProjectionError>,
        >());
    size_of::<SourceContentIdentity<'_, '_, '_>>()
        + size_of::<IdHasher>()
        + size_of::<(&SourceContentIdentity<'_, '_, '_>, &mut IdHasher)>()
        + stage
}

/// Hashes content only after its complete declaration and semantic normalization were validated.
pub(in crate::claims::source) fn identity_after_validation(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    element: &Element,
    anchor: IdentityAnchor<'_>,
    checked: Option<IdentityFacts>,
    native: Option<&StoredNativeValue<'_>>,
) -> Result<ControlFlow<(), ClaimId>, ContentProjectionError> {
    if projection_checkpoint()
        .map_err(|source| ContentProjectionError::FieldProjection {
            field: "content",
            source,
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = (size_of::<SourceContentIdentity<'_, '_, '_>>()
        + size_of::<SourceNode<'_>>()
        + size_of::<FactKey>()
        + size_of::<Option<IdentityFacts>>()) as u64;
    with_identity_scratch(context, bytes, || {
        let ControlFlow::Continue(fact) =
            read_fact(context, source, element, checked.map(|facts| facts.value))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        content_id(&SourceContentIdentity {
            context,
            source: IdentitySource::Node {
                node: &source,
                fact: &fact,
            },
            anchor,
            checked: checked.as_ref(),
            native,
        })
    })
}

/// Hashes the already validated native fields with the same common identity pipeline.
pub(in crate::claims::source) fn identity_from_proved_text(
    context: &SourceContext<'_>,
    text: &dyn StoredClaimIdentityText<'_>,
    element: &Element,
    anchor: IdentityAnchor<'_>,
    checked: &IdentityFacts,
    native: Option<&StoredNativeValue<'_>>,
    admitted: bool,
) -> Result<ControlFlow<(), ClaimId>, ContentProjectionError> {
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let hash = move || {
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        content_id_in_frame(&SourceContentIdentity {
            context,
            source: IdentitySource::Proved {
                text,
                element,
                admitted,
            },
            anchor,
            checked: Some(checked),
            native,
        })
    };
    if admitted {
        in_admitted_identity_scratch(hash)
    } else {
        type HashReply = Result<ControlFlow<(), ClaimId>, ContentProjectionError>;
        let preparing = option_bytes(&hash) + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        // The one-shot operation moves its arguments into the hashing view.
        // Its pending closure is empty during the hash and during transfer.
        let hashing = checked_workspace_size(
            0,
            &[
                size_of::<SourceContentIdentity<'_, '_, '_>>(),
                size_of::<IdHasher>(),
                size_of::<(&SourceContentIdentity<'_, '_, '_>, &mut IdHasher)>(),
                size_of::<Result<ControlFlow<()>, ContentProjectionError>>(),
            ],
        )?;
        let delivering = size_of::<Option<HashReply>>()
            .max(size_of::<
                Result<ControlFlow<(), ControlFlow<(), ClaimId>>, ContentProjectionError>,
            >())
            .max(
                size_of::<ControlFlow<(), ClaimId>>()
                    + size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            );
        let bytes = checked_workspace_size(
            hashing.max(preparing.max(delivering) as u64),
            &[size_of::<bool>()],
        )?;
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let outcome = context.with_local_scratch(bytes, hash, |source| match source {
            ProjectionError::Scratch(source) => ContentProjectionError::Scratch(source),
            source => ContentProjectionError::Projection(source),
        })?;
        Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
    }
}

impl ContentIdentity for SourceContentIdentity<'_, '_, '_> {
    type Error = ContentProjectionError;
    type Stop = ();

    fn with_frame(
        &self,
        hash: impl FnOnce() -> Result<ControlFlow<(), ClaimId>, Self::Error>,
    ) -> Result<ControlFlow<(), ClaimId>, Self::Error> {
        let bytes = size_of::<IdHasher>() as u64;
        self.with_scratch(bytes, hash)
    }

    fn append_fact(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        match self.source {
            IdentitySource::Node { fact, .. } => hasher.fact_key(fact),
            IdentitySource::Proved { element, .. } => {
                let checked = self
                    .checked
                    .ok_or(ContentProjectionError::UnreportedTypedFailure)?;
                hasher.fact_coordinates(*element, checked.value.kind, checked.value.component);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn append_value(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let Some(native) = self.native {
            return append_native_value(
                self.context,
                native,
                hasher,
                self.source.has_admitted_scratch(),
            );
        }
        if let IdentitySource::Proved { text, .. } = self.source {
            let role = self
                .checked
                .and_then(|facts| facts.value.name_role)
                .ok_or(ContentProjectionError::UnreportedTypedFailure)?;
            return hash_proved_text(
                self.context,
                text,
                StoredClaimTextLeaf::Name,
                "name",
                |name| hasher.name_from(name, role),
            );
        }
        let IdentitySource::Node { node, fact } = self.source else {
            return Err(ContentProjectionError::UnreportedTypedFailure);
        };
        if let Some(checked) = self.checked
            && fact.kind() == FactKind::Name
            && let SourceNode::Object(content) = *node
            && content.can_replay_member_paths()
        {
            match append_verified_name(self.context, content, hasher, checked.value.name_role)? {
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(())),
                ControlFlow::Continue(false) => {}
            }
        }
        with_field_result(
            self.context,
            *node,
            "value",
            content_fields::VALUE_POSITION,
            |value| {
                append_value(
                    self.context,
                    value,
                    hasher,
                    self.checked.is_some(),
                    self.checked.map(|facts| facts.value.kind),
                )
            },
        )
    }

    fn append_source_class(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let Some(checked) = self.checked {
            if self.context.checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            hasher.text(checked.class.name());
            return Ok(ControlFlow::Continue(()));
        }
        consume_fixed_field::<SourceClass>(
            self.context,
            self.source.node()?,
            "source",
            content_fields::SOURCE_POSITION,
            |class| {
                hasher.text(class.name());
                Ok(ControlFlow::Continue(()))
            },
        )
    }

    fn append_producer(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let IdentitySource::Proved { text, .. } = self.source {
            for field in [
                StoredClaimTextLeaf::ProducerName,
                StoredClaimTextLeaf::ProducerVersion,
            ] {
                let Some((position, value)) = text.leaf(field) else {
                    let name = match field {
                        StoredClaimTextLeaf::ProducerName => "name",
                        _ => "version",
                    };
                    if hash_proved_text(self.context, text, field, name, |text| {
                        hasher.text_from(text)
                    })?
                    .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    continue;
                };
                if self.context.checkpoint_at(position)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                hasher.text(value);
                if self.context.checkpoint_at(position)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            return Ok(ControlFlow::Continue(()));
        }
        if self.checked.is_some()
            && let IdentitySource::Node {
                node: SourceNode::Object(content),
                ..
            } = self.source
            && content.can_replay_member_paths()
        {
            match append_verified_producer(self.context, content, hasher)? {
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(())),
                ControlFlow::Continue(false) => {}
            }
        }
        with_field_result(
            self.context,
            self.source.node()?,
            "producer",
            content_fields::PRODUCER_POSITION,
            |producer| {
                with_text(self.context, producer, "name", 0, |name| {
                    with_text(self.context, producer, "version", 1, |version| {
                        hash_text_pair(self.context, "producer", name, version, |name, version| {
                            hasher.producer_from(name, version)
                        })
                    })
                })
            },
        )
    }

    fn append_attribution(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let IdentitySource::Proved { text, admitted, .. } = self.source {
            let metadata = self
                .checked
                .and_then(|facts| facts.attribution)
                .ok_or(ContentProjectionError::UnreportedTypedFailure)?;
            if admitted && text.has_proved_plain_extents() {
                return append_plain_attribution(self.context, hasher, metadata, text);
            }
            // The independently admitted proved hash already owns this
            // reply. It remains empty until the attribution append returns.
            let reply = if admitted {
                0
            } else {
                size_of::<Result<ControlFlow<()>, Self::Error>>()
            };
            return append_checked_attribution(
                self.context,
                hasher,
                metadata,
                admitted,
                reply,
                |hasher, field, _| {
                    let leaf_field = match field {
                        AttributionField::Client => StoredClaimTextLeaf::Client,
                        AttributionField::Author => StoredClaimTextLeaf::Author,
                        AttributionField::Model
                            if text.position(StoredClaimTextLeaf::Model).is_none() =>
                        {
                            return Ok(self.context.checkpoint()?);
                        }
                        AttributionField::Model => StoredClaimTextLeaf::Model,
                        AttributionField::LlmPresence | AttributionField::DecisionOrigin => {
                            return Err(ContentProjectionError::UnreportedTypedFailure);
                        }
                    };
                    let Some(leaf) = text.leaf(leaf_field) else {
                        return hash_proved_text(
                            self.context,
                            text,
                            leaf_field,
                            field.name(),
                            |text| hasher.attribution_entry_from(field, text),
                        );
                    };
                    if self.context.checkpoint_at(leaf.0)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    let Ok(ControlFlow::Continue(())) =
                        hasher.attribution_entry_from(field, leaf.1);
                    Ok(self.context.checkpoint_at(leaf.0)?)
                },
            );
        }
        if let Some(facts) = self.checked
            && let IdentitySource::Node {
                node: SourceNode::Object(content),
                ..
            } = self.source
            && content.can_replay_member_paths()
        {
            match append_verified_attribution(self.context, content, hasher, facts.attribution)? {
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(())),
                ControlFlow::Continue(false) => {}
            }
        }
        with_field_result(
            self.context,
            self.source.node()?,
            "attribution",
            content_fields::ATTRIBUTION_POSITION,
            |attribution| {
                append_attribution(self.context, attribution, hasher, self.checked.is_some())
            },
        )
    }

    fn append_evidence(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let Some(evidence) = self.checked.and_then(|facts| facts.evidence) {
            if self.context.checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            hasher.text(evidence.name());
            return Ok(ControlFlow::Continue(()));
        }
        consume_fixed_field::<EvidenceClass>(
            self.context,
            self.source.node()?,
            "evidence",
            content_fields::EVIDENCE_POSITION,
            |evidence| {
                hasher.text(evidence.name());
                Ok(ControlFlow::Continue(()))
            },
        )
    }

    fn append_detail(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if let Some(present) = self.checked.and_then(|facts| facts.detail_present) {
            if self.context.checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if !present {
                return hash_absent_detail(hasher);
            }
            if let IdentitySource::Proved { text, .. } = self.source {
                return hash_proved_text(
                    self.context,
                    text,
                    StoredClaimTextLeaf::Detail,
                    "detail",
                    |detail| hasher.optional_text_from(Some(detail)),
                );
            }
            if let IdentitySource::Node {
                node: SourceNode::Object(content),
                ..
            } = self.source
                && content.can_replay_member_paths()
            {
                return replay_member(self.context, content, &["detail"], |node| {
                    hash_detail(self.context, node, hasher)
                });
            }
        }
        let bytes = size_of::<Result<ControlFlow<(), Option<()>>, ContentProjectionError>>() as u64;
        with_identity_scratch(self.context, bytes, || {
            let ControlFlow::Continue(present) = with_optional_field(
                self.context,
                self.source.node()?,
                "detail",
                content_fields::DETAIL_POSITION,
                |node| hash_detail(self.context, node, hasher),
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if present.is_none() {
                return hash_absent_detail(hasher);
            }
            Ok(ControlFlow::Continue(()))
        })
    }

    fn append_dependencies(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        let bytes = size_of::<Result<ControlFlow<(), Option<()>>, ContentProjectionError>>() as u64;
        self.with_scratch(bytes, || {
            if self.checked.is_some_and(|facts| facts.dependencies_empty) {
                if self.context.checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            } else {
                let ControlFlow::Continue(present) = with_present_field(
                    self.context,
                    self.source.node()?,
                    "dependencies",
                    content_fields::DEPENDENCIES_POSITION,
                    |source| {
                        let ControlFlow::Continue(elements) =
                            SourceIdentityElements::<FactKey>::new(
                                self.context,
                                source,
                                "dependencies",
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        hasher.elements_from(elements, |hasher, key| hasher.fact_key(&key))
                    },
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if present.is_some() {
                    return Ok(ControlFlow::Continue(()));
                }
            }
            let Ok(ControlFlow::Continue(())) =
                hasher.elements_from(std::iter::empty::<FactKey>(), |hasher, key| {
                    hasher.fact_key(&key);
                });
            Ok(ControlFlow::Continue(()))
        })
    }

    fn append_anchor(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if matches!(self.anchor, IdentityAnchor::Inferred) {
            return Ok(ControlFlow::Continue(()));
        }
        let bytes = size_of::<ImageAnchor>() as u64;
        self.with_scratch(bytes, || {
            if self.context.checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let IdentityAnchor::Explicit(anchor) = self.anchor {
                hasher.image_anchor(*anchor);
            }
            Ok(ControlFlow::Continue(()))
        })
    }

    fn append_decision(&self, hasher: &mut IdHasher) -> Result<ControlFlow<()>, Self::Error> {
        if self.checked.is_some_and(|facts| !facts.decision_present) {
            return Ok(self.context.checkpoint()?);
        }
        with_optional_field(
            self.context,
            self.source.node()?,
            "decision",
            content_fields::DECISION_POSITION,
            |decision| {
                {
                    let bytes = size_of::<
                        Result<ControlFlow<(), Option<ConflictMember>>, ContentProjectionError>,
                    >() as u64;
                    let outcome = with_identity_scratch(self.context, bytes, || {
                        consume_fixed_field::<ConflictId>(
                            self.context,
                            decision,
                            "conflict",
                            decision_fields::CONFLICT_POSITION,
                            |conflict| {
                                let ControlFlow::Continue(member) =
                                    read_optional_field::<ConflictMember>(
                                        self.context,
                                        decision,
                                        "member",
                                        decision_fields::MEMBER_POSITION,
                                    )?
                                else {
                                    return Ok(ControlFlow::Break(()));
                                };
                                hasher.decision_prefix(conflict, member);
                                Ok(ControlFlow::Continue(()))
                            },
                        )
                    })?;
                    if outcome.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                with_field_result(
                    self.context,
                    decision,
                    "predecessors",
                    decision_fields::PREDECESSORS_POSITION,
                    |source| {
                        let ControlFlow::Continue(elements) =
                            SourceIdentityElements::<ClaimId>::new(
                                self.context,
                                source,
                                "predecessors",
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        hasher.predecessors_from(elements)
                    },
                )
            },
        )
        .map(|outcome| outcome.map_continue(|_| ()))
    }
}

fn hash_detail(
    context: &SourceContext<'_>,
    node: SourceNode<'_>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    consume_text_node(node, &mut |text| {
        hash_text(context, "detail", text, |text| {
            hasher.optional_text_from(Some(text))
        })
    })
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every detail path returns the failure type of its caller"
)]
pub(super) fn hash_absent_detail<Failure>(
    hasher: &mut IdHasher,
) -> Result<ControlFlow<()>, Failure> {
    let Ok(ControlFlow::Continue(())) = hasher.optional_text_from::<&str>(None);
    Ok(ControlFlow::Continue(()))
}

/// Bytes of the slot that holds a value until it is taken.
const fn option_bytes<T>(_: &T) -> usize {
    size_of::<Option<T>>()
}

fn append_verified_producer(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<(), bool>, ContentProjectionError> {
    const NAME: &[&str] = &["producer", "name"];
    const VERSION: &[&str] = &["producer", "version"];
    let bytes = const {
        checked_workspace_size(
            0,
            &[
                size_of::<Result<ControlFlow<(), bool>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<()>, ContentProjectionError>>(),
            ],
        )
    }?;
    with_identity_scratch(context, bytes, || {
        if !content.has_observed_text_path(NAME) || !content.has_observed_text_path(VERSION) {
            let ControlFlow::Continue(named) =
                replay_member(context, content, &["producer"], |node| {
                    Ok(ControlFlow::Continue(matches!(node, SourceNode::Object(_))))
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if !named {
                return Ok(ControlFlow::Continue(false));
            }
        }
        if append_producer_text(context, content, hasher, NAME)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        append_producer_text(context, content, hasher, VERSION)
            .map(|flow| flow.map_continue(|()| true))
    })
}

fn append_producer_text(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    path: &[&str],
) -> Result<ControlFlow<()>, ContentProjectionError> {
    replay_text_member(context, content, path, |node| {
        consume_text_node(node, &mut |text| {
            hash_text(context, "producer", text, |text| hasher.text_from(text))
        })
    })
}

fn read_fact(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    element: &Element,
    checked: Option<ValueIdentity>,
) -> Result<ControlFlow<(), FactKey>, ContentProjectionError> {
    let bytes = const {
        checked_workspace_size(
            0,
            &[
                size_of::<(Element, FactKind, Option<FactComponent>)>(),
                size_of::<Option<ValueIdentity>>(),
                size_of::<FactKey>(),
            ],
        )
    }?;
    with_identity_scratch(context, bytes, || {
        if let Some(checked) = checked
            && !checked.needs_component()
        {
            if context.checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(ControlFlow::Continue(fact_key(
                *element,
                checked.kind,
                checked.component,
            )));
        }
        read_fact_from_value(context, source, element, checked)
    })
}

fn read_fact_from_value(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    element: &Element,
    checked: Option<ValueIdentity>,
) -> Result<ControlFlow<(), FactKey>, ContentProjectionError> {
    with_field_result(
        context,
        source,
        "value",
        content_fields::VALUE_POSITION,
        |value| -> Result<ControlFlow<(), FactKey>, ContentProjectionError> {
            let kind = if let Some(checked) = checked {
                if context.checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                checked.kind
            } else {
                let ControlFlow::Continue(kind) = read_value_kind(context, value)? else {
                    return Ok(ControlFlow::Break(()));
                };
                kind
            };
            let component = match kind {
                FactKind::DataType => with_field_result(
                    context,
                    value,
                    "assertion",
                    0,
                    |assertion| -> Result<_, ContentProjectionError> {
                        Ok(read_type_scope(context, assertion)?
                            .map_continue(crate::value::DataTypeAssertionScope::fact_component))
                    },
                )?,
                FactKind::CallingConvention => with_field_result(
                    context,
                    value,
                    "assertion",
                    0,
                    |assertion| -> Result<_, ContentProjectionError> {
                        Ok(read_convention_scope(context, assertion)?
                            .map_continue(crate::value::ConventionAssertionScope::fact_component))
                    },
                )?,
                FactKind::Prototype => {
                    let bytes = size_of::<
                        Result<ControlFlow<(), PrototypeAssertion>, ContentProjectionError>,
                    >() as u64;
                    with_identity_scratch(context, bytes, || {
                        Ok(
                            read_field::<PrototypeAssertion>(context, value, "assertion", 0)?
                                .map_continue(|assertion| assertion.fact_component()),
                        )
                    })?
                }
                FactKind::SwitchLayout
                | FactKind::SwitchTargets
                | FactKind::CrossReferences
                | FactKind::CallTargets
                | FactKind::Name
                | FactKind::Comment
                | FactKind::FunctionBoundaries
                | FactKind::NoReturn => ControlFlow::Continue(None),
            };
            let ControlFlow::Continue(component) = component else {
                return Ok(ControlFlow::Break(()));
            };
            Ok(ControlFlow::Continue(fact_key(*element, kind, component)))
        },
    )
}

fn fact_key(element: Element, kind: FactKind, component: Option<FactComponent>) -> FactKey {
    let key = FactKey::builder().element(element).kind(kind).build();
    match component {
        Some(component) => key.with_component(component),
        None => key,
    }
}
