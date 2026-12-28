use std::ops::ControlFlow;

use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use precision_pass_host::PassBudget;
use precision_wire_model::{WireNode, WireText, WireValue};

use crate::mapping::pagination::resource_failure;

const DECIMAL_RADIX: u32 = 10;

macro_rules! field_is {
    ($context:expr, $field:expr, $name:literal) => {
        projected!(SourceProjection::field_matches(
            Some($context),
            $field,
            $name
        ))
    };
}

macro_rules! projected {
    ($operation:expr) => {
        match $operation? {
            ControlFlow::Continue(value) => value,
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    };
}

/// Bounded traversal of one scoped source projection.
pub(super) struct SourceProjection;

impl SourceProjection {
    pub(super) fn projection_failure(
        source: precision_wire_model::ProjectionError,
    ) -> ConnectError {
        ConnectError::internal("native metadata projection refused").with_source(source)
    }

    pub(super) fn checkpoint() -> Result<ControlFlow<()>, ConnectError> {
        precision_wire_model::projection_checkpoint().map_err(Self::projection_failure)
    }

    fn field_matches(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        field: WireText<'_>,
        name: &str,
    ) -> Result<ControlFlow<(), bool>, ConnectError> {
        match context {
            Some(context) => field.try_equals_in(name, context),
            None => field.try_equals(name),
        }
        .map_err(Self::projection_failure)
    }

    fn visited(
        result: Result<
            precision_wire_model::Projection,
            precision_wire_model::ProjectionVisitError<ConnectError>,
        >,
    ) -> Result<ControlFlow<()>, ConnectError> {
        match result {
            Ok(precision_wire_model::Projection::Completed) => Ok(ControlFlow::Continue(())),
            Ok(precision_wire_model::Projection::Stopped) => Ok(ControlFlow::Break(())),
            Err(precision_wire_model::ProjectionVisitError::Visitor { source }) => Err(source),
            Err(precision_wire_model::ProjectionVisitError::Projection { source }) => {
                Err(ConnectError::internal("native metadata projection refused")
                    .with_source(source))
            }
        }
    }

    fn text_node_in(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), String>, ConnectError> {
        Self::text_node_with_context(Some(context), node, budget)
    }

    fn text_node_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), String>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match node {
            WireNode::Text(text) => match context {
                Some(context) => Self::text_with_context(Some(context), text, budget),
                None => Self::text(text, budget),
            },
            _ => Err(Self::invalid()),
        }
    }

    pub(super) fn unsigned(node: WireNode<'_>) -> Result<ControlFlow<(), u64>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match node {
            WireNode::Unsigned(value) => Ok(ControlFlow::Continue(value)),
            _ => Err(Self::invalid()),
        }
    }

    #[cfg(test)]
    pub(super) fn decimal(
        node: WireNode<'_>,
        budget: &PassBudget<'_>,
    ) -> Result<ControlFlow<(), u64>, ConnectError> {
        Self::decimal_with_context(None, node, budget)
    }

    fn decimal_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &PassBudget<'_>,
    ) -> Result<ControlFlow<(), u64>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let WireNode::Text(text) = node else {
            return Err(Self::invalid());
        };
        let mut value = 0_u64;
        let mut visit = |character: char| {
            budget.checkpoint().map_err(resource_failure)?;
            let digit = character
                .to_digit(DECIMAL_RADIX)
                .ok_or_else(Self::invalid)?;
            let next = value
                .checked_mul(u64::from(DECIMAL_RADIX))
                .and_then(|value| value.checked_add(u64::from(digit)))
                .ok_or_else(Self::invalid)?;
            value = next;
            Ok(ControlFlow::Continue(()))
        };
        let visited = Self::visited(match context {
            Some(context) => precision_wire_model::try_visit_text_in(context, text, &mut visit),
            None => precision_wire_model::try_visit_text(text, &mut visit),
        })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let empty = text.utf8_len() == 0;
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if empty {
            return Err(Self::invalid());
        }
        Ok(ControlFlow::Continue(value))
    }

    pub(super) fn text(
        text: WireText<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), String>, ConnectError> {
        Self::text_with_context(None, text, budget)
    }

    fn text_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        text: WireText<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), String>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let length = text.utf8_len();
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<String>(length)
            .map_err(resource_failure)?;
        let mut output = String::new();
        output.try_reserve_exact(length).map_err(|source| {
            ConnectError::internal("native metadata text allocation refused").with_source(source)
        })?;
        let mut visit = |character: char| {
            budget.checkpoint().map_err(resource_failure)?;
            let next = output
                .len()
                .checked_add(character.len_utf8())
                .ok_or_else(Self::invalid)?;
            if next > length {
                return Err(Self::invalid());
            }
            output.push(character);
            Ok(ControlFlow::Continue(()))
        };
        let visited = Self::visited(match context {
            Some(context) => precision_wire_model::try_visit_text_in(context, text, &mut visit),
            None => precision_wire_model::try_visit_text(text, &mut visit),
        })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if output.len() != length {
            return Err(Self::invalid());
        }
        Ok(ControlFlow::Continue(output))
    }

    pub(super) fn object_in(
        context: &precision_wire_model::SourceContext<'_>,
        value: &dyn WireValue,
        visit: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, ConnectError>,
    ) -> Result<ControlFlow<()>, ConnectError> {
        Self::root_in(context, value, &mut |node| {
            Self::members_with_context(Some(context), node, visit)
        })
    }

    pub(super) fn root_in(
        context: &precision_wire_model::SourceContext<'_>,
        value: &dyn WireValue,
        visit: &mut impl FnMut(WireNode<'_>) -> Result<ControlFlow<()>, ConnectError>,
    ) -> Result<ControlFlow<()>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::visited(precision_wire_model::try_project_in(context, value, visit))
    }

    #[cfg(test)]
    pub(super) fn members(
        node: WireNode<'_>,
        visit: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, ConnectError>,
    ) -> Result<ControlFlow<()>, ConnectError> {
        Self::members_with_context(None, node, visit)
    }

    fn members_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        visit: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, ConnectError>,
    ) -> Result<ControlFlow<()>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let WireNode::Object(object) = node else {
            return Err(Self::invalid());
        };
        Self::visited(match context {
            Some(context) => precision_wire_model::try_visit_members_in(context, object, visit),
            None => precision_wire_model::try_visit_members(object, visit),
        })
    }

    fn elements_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        visit: &mut impl FnMut(WireNode<'_>) -> Result<ControlFlow<()>, ConnectError>,
    ) -> Result<ControlFlow<()>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let WireNode::Sequence(sequence) = node else {
            return Err(Self::invalid());
        };
        Self::visited(match context {
            Some(context) => precision_wire_model::try_visit_elements_in(context, sequence, visit),
            None => precision_wire_model::try_visit_elements(sequence, visit),
        })
    }

    pub(super) fn resource_limits_in(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), Vec<wire::NativeResourceLimit>>, ConnectError> {
        Self::resource_limits_with_context(Some(context), node, budget)
    }

    fn resource_limits_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), Vec<wire::NativeResourceLimit>>, ConnectError> {
        let mut count = 0_usize;
        if Self::members_with_context(context, node, &mut |_, _| {
            budget.checkpoint().map_err(resource_failure)?;
            count = count.checked_add(1).ok_or_else(Self::invalid)?;
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<Vec<wire::NativeResourceLimit>>(
                count.saturating_mul(size_of::<wire::NativeResourceLimit>()),
            )
            .map_err(resource_failure)?;
        let mut limits = Vec::new();
        limits.try_reserve_exact(count).map_err(|source| {
            ConnectError::internal("native resource allocation refused").with_source(source)
        })?;
        if Self::members_with_context(context, node, &mut |name, value| {
            budget.checkpoint().map_err(resource_failure)?;
            let bound = match context {
                Some(context) => {
                    precision_resource_bounds::ResourceBound::from_wire_name_in(name, context)
                }
                None => precision_resource_bounds::ResourceBound::from_wire_name(name),
            }
            .map_err(Self::projection_failure)?;
            let ControlFlow::Continue(bound) = bound else {
                return Ok(ControlFlow::Break(()));
            };
            let bound = bound.ok_or_else(Self::invalid)?;
            let ControlFlow::Continue(limit) = Self::decimal_with_context(context, value, budget)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            budget
                .charge_storage::<String>(bound.name().len())
                .map_err(resource_failure)?;
            budget
                .charge_storage::<String>(bound.unit().name().len())
                .map_err(resource_failure)?;
            limits.push(wire::NativeResourceLimit {
                name: bound.name().to_owned(),
                unit: bound.unit().name().to_owned(),
                limit,
                ..Default::default()
            });
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(limits))
    }

    fn text_list_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), Vec<String>>, ConnectError> {
        let mut count = 0_usize;
        if Self::elements_with_context(context, node, &mut |_| {
            budget.checkpoint().map_err(resource_failure)?;
            count = count.checked_add(1).ok_or_else(Self::invalid)?;
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<Vec<String>>(count.saturating_mul(size_of::<String>()))
            .map_err(resource_failure)?;
        let mut values = Vec::new();
        values.try_reserve_exact(count).map_err(|source| {
            ConnectError::internal("native metadata list allocation refused").with_source(source)
        })?;
        if Self::elements_with_context(context, node, &mut |value| {
            let ControlFlow::Continue(value) =
                Self::text_node_with_context(context, value, budget)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            values.push(value);
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(values))
    }

    fn producer_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeProducerIdentity>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeProducerIdentity>(0)
            .map_err(resource_failure)?;
        let mut name = None;
        let mut version = None;
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            let ControlFlow::Continue(is_name) = Self::field_matches(context, field, "name")?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if is_name {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                name = Some(text);
            } else {
                match Self::field_matches(context, field, "version")? {
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    ControlFlow::Continue(true) => {
                        let ControlFlow::Continue(text) =
                            Self::text_node_with_context(context, value, budget)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        version = Some(text);
                    }
                    ControlFlow::Continue(false) => {}
                }
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeProducerIdentity {
            name: name.ok_or_else(Self::invalid)?,
            version: version.ok_or_else(Self::invalid)?,
            ..Default::default()
        }))
    }

    fn provider_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeProviderDescriptor>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeProviderDescriptor>(0)
            .map_err(resource_failure)?;
        let (mut name, mut version, mut artifact, mut configuration, mut frozen_inputs) =
            (None, None, None, None, None);
        let mut declared_semantics = None;
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if projected!(Self::field_matches(context, field, "name")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                name = Some(text);
            } else if projected!(Self::field_matches(context, field, "version")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                version = Some(text);
            } else if projected!(Self::field_matches(context, field, "artifact")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                artifact = Some(text);
            } else if projected!(Self::field_matches(context, field, "configuration")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                configuration = Some(text);
            } else if projected!(Self::field_matches(context, field, "frozen_inputs")) {
                let ControlFlow::Continue(list) =
                    Self::text_list_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                frozen_inputs = Some(list);
            } else if projected!(Self::field_matches(context, field, "declared_semantics"))
                && !matches!(value, WireNode::Null)
            {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                declared_semantics = Some(text);
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeProviderDescriptor {
            name: name.ok_or_else(Self::invalid)?,
            version: version.ok_or_else(Self::invalid)?,
            artifact: artifact.ok_or_else(Self::invalid)?,
            configuration: configuration.ok_or_else(Self::invalid)?,
            frozen_inputs: frozen_inputs.unwrap_or_default(),
            declared_semantics,
            ..Default::default()
        }))
    }

    fn cache_identity_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeCacheIdentity>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeCacheIdentity>(0)
            .map_err(resource_failure)?;
        let (mut input, mut producer, mut configuration) = (None, None, None);
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if projected!(Self::field_matches(context, field, "input")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                input = Some(text);
            } else if projected!(Self::field_matches(context, field, "producer")) {
                let ControlFlow::Continue(identity) =
                    Self::producer_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                producer = Some(identity);
            } else if projected!(Self::field_matches(context, field, "configuration")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                configuration = Some(text);
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeCacheIdentity {
            input: input.ok_or_else(Self::invalid)?,
            producer: producer.ok_or_else(Self::invalid)?.into(),
            configuration: configuration.ok_or_else(Self::invalid)?,
            ..Default::default()
        }))
    }

    fn request_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeAnalysisRequestRecord>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeAnalysisRequestRecord>(0)
            .map_err(resource_failure)?;
        let (mut input, mut producer, mut entry_points, mut minimum) = (None, None, None, None);
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if projected!(Self::field_matches(context, field, "input")) {
                let ControlFlow::Continue(text) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                input = Some(text);
            } else if projected!(Self::field_matches(context, field, "producer")) {
                let ControlFlow::Continue(identity) =
                    Self::producer_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                producer = Some(identity);
            } else if projected!(Self::field_matches(context, field, "additional_entries")) {
                let mut count = 0_usize;
                if Self::elements_with_context(context, value, &mut |_| {
                    count = count.checked_add(1).ok_or_else(Self::invalid)?;
                    budget.checkpoint().map_err(resource_failure)?;
                    Ok(ControlFlow::Continue(()))
                })?
                .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                budget
                    .charge_storage::<Vec<u64>>(count.saturating_mul(size_of::<u64>()))
                    .map_err(resource_failure)?;
                let mut entries = Vec::new();
                entries.try_reserve_exact(count).map_err(|source| {
                    ConnectError::internal("native entry allocation refused").with_source(source)
                })?;
                if Self::elements_with_context(context, value, &mut |entry| {
                    budget.checkpoint().map_err(resource_failure)?;
                    let ControlFlow::Continue(entry) =
                        Self::decimal_with_context(context, entry, budget)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    entries.push(entry);
                    Ok(ControlFlow::Continue(()))
                })?
                .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                entry_points = Some(entries);
            } else if projected!(Self::field_matches(
                context,
                field,
                "minimum_string_characters"
            )) {
                minimum = Some(
                    u32::try_from(projected!(Self::unsigned(value)))
                        .map_err(|_| Self::invalid())?,
                );
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeAnalysisRequestRecord {
            input: input.ok_or_else(Self::invalid)?,
            producer: producer.ok_or_else(Self::invalid)?.into(),
            entry_points: entry_points.ok_or_else(Self::invalid)?,
            minimum_string_characters: minimum.ok_or_else(Self::invalid)?,
            ..Default::default()
        }))
    }

    fn stage_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
    ) -> Result<
        ControlFlow<(), precision_contract::precision::location::v1::ImageStage>,
        ConnectError,
    > {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let WireNode::Text(text) = node else {
            return Err(Self::invalid());
        };
        let stage = if projected!(Self::field_matches(context, text, "file_image")) {
            precision_binary_model::ImageStage::FileImage
        } else if projected!(Self::field_matches(context, text, "runtime_image")) {
            precision_binary_model::ImageStage::RuntimeImage
        } else {
            return Err(Self::invalid());
        };
        Ok(ControlFlow::Continue(
            crate::mapping::stage_mapping::StageMapping::stage(stage),
        ))
    }

    fn fact_kinds_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<
        ControlFlow<
            (),
            Vec<buffa::EnumValue<precision_contract::precision::annotation::v1::FactKind>>,
        >,
        ConnectError,
    > {
        let mut count = 0_usize;
        if Self::elements_with_context(context, node, &mut |_| {
            count = count.checked_add(1).ok_or_else(Self::invalid)?;
            budget.checkpoint().map_err(resource_failure)?;
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        budget.charge_storage::<Vec<buffa::EnumValue<precision_contract::precision::annotation::v1::FactKind>>>(count.saturating_mul(size_of::<buffa::EnumValue<precision_contract::precision::annotation::v1::FactKind>>())).map_err(resource_failure)?;
        let mut kinds = Vec::new();
        kinds.try_reserve_exact(count).map_err(|source| {
            ConnectError::internal("native fact kind allocation refused").with_source(source)
        })?;
        if Self::elements_with_context(context, node, &mut |value| {
            budget.checkpoint().map_err(resource_failure)?;
            let WireNode::Text(text) = value else {
                return Err(Self::invalid());
            };
            let mut matched = None;
            for kind in precision_claims::FactKind::ALL {
                match Self::field_matches(context, text, kind.name())? {
                    ControlFlow::Continue(true) => {
                        matched = Some(kind);
                        break;
                    }
                    ControlFlow::Continue(false) => {}
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                }
            }
            let kind = matched.ok_or_else(Self::invalid)?;
            kinds.push(
                crate::mapping::fact_metadata_mapping::FactMetadataMapping::fact_kind(kind).into(),
            );
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(kinds))
    }

    fn scope_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeOutputScope>, ConnectError> {
        let (mut tag, mut input, mut stage, mut kinds, mut types) = (None, None, None, None, None);
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if projected!(Self::field_matches(context, field, "scope")) {
                let WireNode::Text(text) = value else {
                    return Err(Self::invalid());
                };
                tag = Some(
                    if projected!(Self::field_matches(context, text, "address")) {
                        true
                    } else if projected!(Self::field_matches(context, text, "types")) {
                        false
                    } else {
                        return Err(Self::invalid());
                    },
                );
            } else if projected!(Self::field_matches(context, field, "input")) {
                let ControlFlow::Continue(item) =
                    Self::text_node_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                input = Some(item);
            } else if projected!(Self::field_matches(context, field, "stage")) {
                let ControlFlow::Continue(item) = Self::stage_with_context(context, value)? else {
                    return Ok(ControlFlow::Break(()));
                };
                stage = Some(item);
            } else if projected!(Self::field_matches(context, field, "kinds")) {
                let ControlFlow::Continue(item) =
                    Self::fact_kinds_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                kinds = Some(item);
            } else if projected!(Self::field_matches(context, field, "types")) {
                let ControlFlow::Continue(item) =
                    Self::text_list_with_context(context, value, budget)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                types = Some(item);
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let kinds = kinds.ok_or_else(Self::invalid)?;
        let scope = if tag.ok_or_else(Self::invalid)? {
            budget
                .charge_storage::<wire::NativeAddressScope>(0)
                .map_err(resource_failure)?;
            wire::native_output_scope::Scope::Address(Box::new(wire::NativeAddressScope {
                input: input.ok_or_else(Self::invalid)?,
                stage: stage.ok_or_else(Self::invalid)?.into(),
                kinds,
                ..Default::default()
            }))
        } else {
            budget
                .charge_storage::<wire::NativeTypeScope>(0)
                .map_err(resource_failure)?;
            wire::native_output_scope::Scope::Types(Box::new(wire::NativeTypeScope {
                type_ids: types.ok_or_else(Self::invalid)?,
                kinds,
                ..Default::default()
            }))
        };
        Ok(ControlFlow::Continue(wire::NativeOutputScope {
            scope: Some(scope),
            ..Default::default()
        }))
    }

    fn scopes_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), Vec<wire::NativeOutputScope>>, ConnectError> {
        let mut count = 0_usize;
        if Self::elements_with_context(context, node, &mut |_| {
            count = count.checked_add(1).ok_or_else(Self::invalid)?;
            budget.checkpoint().map_err(resource_failure)?;
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<Vec<wire::NativeOutputScope>>(
                count.saturating_mul(size_of::<wire::NativeOutputScope>()),
            )
            .map_err(resource_failure)?;
        let mut scopes = Vec::new();
        scopes.try_reserve_exact(count).map_err(|source| {
            ConnectError::internal("native scope allocation refused").with_source(source)
        })?;
        if Self::elements_with_context(context, node, &mut |scope| {
            let ControlFlow::Continue(scope) = Self::scope_with_context(context, scope, budget)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            scopes.push(scope);
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(scopes))
    }

    pub(super) fn recipe_in(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeRecipe>, ConnectError> {
        Self::recipe_with_context(Some(context), node, budget)
    }

    fn recipe_with_context(
        context: Option<&precision_wire_model::SourceContext<'_>>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeRecipe>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeRecipe>(0)
            .map_err(resource_failure)?;
        let (mut identity, mut request, mut stage, mut mapping, mut load_origin, mut decoder) =
            (None, None, None, None, None, None);
        let (mut metadata, mut artifact, mut bounds, mut qualification, mut scope) =
            (None, None, None, None, None);
        if Self::members_with_context(context, node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if projected!(Self::field_matches(context, field, "identity")) {
                identity = Some(projected!(Self::cache_identity_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "request")) {
                request = Some(projected!(Self::request_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "stage")) {
                stage = Some(projected!(Self::stage_with_context(context, value)));
            } else if projected!(Self::field_matches(context, field, "mapping")) {
                mapping = Some(projected!(Self::text_node_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "load_origin")) {
                load_origin = Some(projected!(Self::provider_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "decoder")) {
                decoder = Some(projected!(Self::provider_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "metadata"))
                && !matches!(value, WireNode::Null)
            {
                metadata = Some(projected!(Self::provider_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "artifact")) {
                artifact = Some(projected!(Self::text_node_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "bounds")) {
                bounds = Some(projected!(Self::resource_limits_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "qualification")) {
                qualification = Some(projected!(Self::text_node_with_context(
                    context, value, budget
                )));
            } else if projected!(Self::field_matches(context, field, "scope")) {
                scope = Some(projected!(Self::scopes_with_context(
                    context, value, budget
                )));
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeRecipe {
            identity: identity.ok_or_else(Self::invalid)?.into(),
            request: request.ok_or_else(Self::invalid)?.into(),
            stage: stage.ok_or_else(Self::invalid)?.into(),
            mapping: mapping.ok_or_else(Self::invalid)?,
            load_origin: load_origin.ok_or_else(Self::invalid)?.into(),
            decoder: decoder.ok_or_else(Self::invalid)?.into(),
            metadata: metadata.into(),
            artifact: artifact.ok_or_else(Self::invalid)?,
            bounds: bounds.ok_or_else(Self::invalid)?,
            qualification: qualification.ok_or_else(Self::invalid)?,
            scope: scope.ok_or_else(Self::invalid)?,
            ..Default::default()
        }))
    }

    pub(super) fn state(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
        hold: &mut impl FnMut(
            precision_journal::RetentionLimit,
        )
            -> Result<ControlFlow<(), precision_journal::RetentionHold>, ConnectError>,
    ) -> Result<ControlFlow<(), wire::NativeNamespaceState>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeNamespaceState>(0)
            .map_err(resource_failure)?;
        let (mut tag, mut cause) = (None, None);
        if Self::members_with_context(Some(context), node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if field_is!(context, field, "state") {
                tag = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "cause") {
                cause = Some(projected!(Self::pending(context, value, budget, hold)));
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let state = match tag.as_deref() {
            Some("current") => wire::native_namespace_state::State::Current(true),
            Some("pending") => wire::native_namespace_state::State::Pending(Box::new(
                cause.ok_or_else(Self::invalid)?,
            )),
            _ => return Err(Self::invalid()),
        };
        Ok(ControlFlow::Continue(wire::NativeNamespaceState {
            state: Some(state),
            ..Default::default()
        }))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match over the causes a namespace can be pending on"
    )]
    fn pending(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
        hold: &mut impl FnMut(
            precision_journal::RetentionLimit,
        )
            -> Result<ControlFlow<(), precision_journal::RetentionHold>, ConnectError>,
    ) -> Result<ControlFlow<(), wire::NativePendingCause>, ConnectError> {
        use wire::native_pending_cause::Cause;
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativePendingCause>(0)
            .map_err(resource_failure)?;
        let (
            mut tag,
            mut producer,
            mut confirmed,
            mut observed,
            mut candidate,
            mut evidence,
            mut limit,
            mut namespaces,
        ) = (None, None, None, None, None, None, None, None);
        if Self::members_with_context(Some(context), node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if field_is!(context, field, "cause") {
                tag = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "producer") {
                producer = Some(projected!(Self::producer_with_context(
                    Some(context),
                    value,
                    budget
                )));
            } else if field_is!(context, field, "confirmed") {
                confirmed = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "observed") {
                observed = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "candidate") {
                candidate = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "evidence") {
                evidence = Some(projected!(Self::text_node_in(context, value, budget)));
            } else if field_is!(context, field, "namespaces") {
                namespaces = Some(projected!(Self::text_list_with_context(
                    Some(context),
                    value,
                    budget
                )));
            } else if field_is!(context, field, "limit") {
                let WireNode::Text(text) = value else {
                    return Err(Self::invalid());
                };
                limit = Some(if field_is!(context, text, "entry_count") {
                    precision_journal::RetentionLimit::EntryCount
                } else if field_is!(context, text, "pass_memory") {
                    precision_journal::RetentionLimit::PassMemory
                } else {
                    return Err(Self::invalid());
                });
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let cause = match tag.as_deref() {
            Some("changed_reads") => Cause::ChangedReads(true),
            Some("missing_output") => Cause::MissingOutput(true),
            Some("reconstruction_required") => Cause::ReconstructionRequired(true),
            Some("invoking") => Cause::Invoking(true),
            Some("unavailable_producer") => {
                Cause::UnavailableProducer(Box::new(producer.ok_or_else(Self::invalid)?))
            }
            Some("recipe_changed") => Cause::RecipeChanged(true),
            Some("cycle") => {
                budget
                    .charge_storage::<wire::NativeDependencyCycle>(0)
                    .map_err(resource_failure)?;
                Cause::Cycle(Box::new(wire::NativeDependencyCycle {
                    namespaces: namespaces.ok_or_else(Self::invalid)?,
                    ..Default::default()
                }))
            }
            Some("drift") => {
                budget
                    .charge_storage::<wire::NativeDrift>(
                        super::constants::CONFIRMING_OPERATION.len(),
                    )
                    .map_err(resource_failure)?;
                Cause::Drift(Box::new(wire::NativeDrift {
                    confirmed_content_digest: confirmed.ok_or_else(Self::invalid)?,
                    observed_content_digest: observed.ok_or_else(Self::invalid)?,
                    confirming_operation: super::constants::CONFIRMING_OPERATION.to_owned(),
                    ..Default::default()
                }))
            }
            Some("baseline_unavailable") => {
                budget
                    .charge_storage::<wire::NativeBaselineUnavailable>(
                        super::constants::RECOVERY_CONFIRMING_OPERATION.len(),
                    )
                    .map_err(resource_failure)?;
                Cause::BaselineUnavailable(Box::new(wire::NativeBaselineUnavailable {
                    candidate_content_digest: candidate.ok_or_else(Self::invalid)?,
                    evidence_address: evidence.ok_or_else(Self::invalid)?,
                    confirming_operation: super::constants::RECOVERY_CONFIRMING_OPERATION
                        .to_owned(),
                    ..Default::default()
                }))
            }
            Some("retention_bound") => {
                let limit = limit.ok_or_else(Self::invalid)?;
                budget
                    .charge_storage::<precision_journal::RetentionHold>(0)
                    .map_err(resource_failure)?;
                let figures = projected!(hold(limit));
                let remedy = super::constants::retention_remedy(limit);
                budget
                    .charge_storage::<wire::NativeRetentionBound>(
                        limit.name().len().saturating_add(remedy.len()),
                    )
                    .map_err(resource_failure)?;
                Cause::RetentionBound(Box::new(wire::NativeRetentionBound {
                    bound: limit.name().to_owned(),
                    remedy: remedy.to_owned(),
                    limit: figures.limit_value,
                    measure: figures.measure,
                    ..Default::default()
                }))
            }
            _ => return Err(Self::invalid()),
        };
        Ok(ControlFlow::Continue(wire::NativePendingCause {
            cause: Some(cause),
            ..Default::default()
        }))
    }

    pub(super) fn revision(
        context: &precision_wire_model::SourceContext<'_>,
        node: WireNode<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<
        ControlFlow<(), precision_contract::precision::annotation::v1::AnalysisRevision>,
        ConnectError,
    > {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<precision_contract::precision::annotation::v1::AnalysisRevision>(0)
            .map_err(resource_failure)?;
        let (mut canonical, mut derived, mut incarnation, mut view) = (None, None, None, None);
        if Self::members_with_context(Some(context), node, &mut |field, value| {
            budget.checkpoint().map_err(resource_failure)?;
            if field_is!(context, field, "canonical") {
                canonical = Some(projected!(Self::decimal_with_context(
                    Some(context),
                    value,
                    budget
                )));
            } else if field_is!(context, field, "derived") {
                derived = Some(projected!(Self::decimal_with_context(
                    Some(context),
                    value,
                    budget
                )));
            } else if field_is!(context, field, "incarnation") {
                incarnation = Some(projected!(Self::text_node_with_context(
                    Some(context),
                    value,
                    budget
                )));
            } else if field_is!(context, field, "view") {
                view = Some(projected!(Self::text_node_with_context(
                    Some(context),
                    value,
                    budget
                )));
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(
            precision_contract::precision::annotation::v1::AnalysisRevision {
                canonical: canonical.ok_or_else(Self::invalid)?,
                derived: derived.ok_or_else(Self::invalid)?,
                incarnation: incarnation.ok_or_else(Self::invalid)?,
                view: view.ok_or_else(Self::invalid)?,
                ..Default::default()
            },
        ))
    }

    pub(super) fn production(
        context: &precision_wire_model::SourceContext<'_>,
        value: &dyn WireValue,
        bounds: &precision_resource_bounds::ResourceBounds,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), wire::NativeNamespaceProduction>, ConnectError> {
        if Self::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        budget
            .charge_storage::<wire::NativeNamespaceProduction>(0)
            .map_err(resource_failure)?;
        let (mut recipe, mut revision, mut mapping, mut bytes, mut memory, mut digest) =
            (None, None, None, None, None, None);
        let (
            mut claims,
            mut reads,
            mut references,
            mut return_reads,
            mut return_queries,
            mut refusals,
        ) = (None, None, None, None, None, None);
        if Self::object_in(context, value, &mut |field, node| {
            budget.checkpoint().map_err(resource_failure)?;
            if field_is!(context, field, "recipe") {
                recipe = Some(projected!(Self::recipe_in(context, node, budget)));
            } else if field_is!(context, field, "read_revision") && !matches!(node, WireNode::Null)
            {
                revision = Some(projected!(Self::revision(context, node, budget)));
            } else if field_is!(context, field, "mapping") && !matches!(node, WireNode::Null) {
                mapping = Some(projected!(Self::text_node_in(context, node, budget)));
            } else if field_is!(context, field, "bytes") {
                bytes = Some(projected!(Self::unsigned(node)));
            } else if field_is!(context, field, "memory") {
                memory = Some(projected!(Self::unsigned(node)));
            } else if field_is!(context, field, "content_digest") {
                digest = Some(projected!(Self::text_node_in(context, node, budget)));
            } else if field_is!(context, field, "counts")
                && Self::members_with_context(Some(context), node, &mut |name, count| {
                    budget.checkpoint().map_err(resource_failure)?;
                    if field_is!(context, name, "claims") {
                        claims = Some(projected!(Self::unsigned(count)));
                    } else if field_is!(context, name, "reads") {
                        reads = Some(projected!(Self::unsigned(count)));
                    } else if field_is!(context, name, "references") {
                        references = Some(projected!(Self::unsigned(count)));
                    } else if field_is!(context, name, "return_reads") {
                        return_reads = Some(projected!(Self::unsigned(count)));
                    } else if field_is!(context, name, "return_queries") {
                        return_queries = Some(projected!(Self::unsigned(count)));
                    } else if field_is!(context, name, "refusals") {
                        refusals = Some(projected!(Self::unsigned(count)));
                    }
                    Ok(ControlFlow::Continue(()))
                })?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(wire::NativeNamespaceProduction {
            recipe: recipe.ok_or_else(Self::invalid)?.into(),
            read_revision: revision.into(),
            qualification_mapping: mapping,
            bytes: bytes.ok_or_else(Self::invalid)?,
            bytes_verified: memory.ok_or_else(Self::invalid)?
                <= bounds.limit(precision_resource_bounds::ResourceBound::PassMemory),
            claim_rows: claims.ok_or_else(Self::invalid)?,
            read_rows: reads.ok_or_else(Self::invalid)?,
            reference_rows: references.ok_or_else(Self::invalid)?,
            return_read_rows: return_reads.ok_or_else(Self::invalid)?,
            return_query_rows: return_queries.ok_or_else(Self::invalid)?,
            refusal_rows: refusals.ok_or_else(Self::invalid)?,
            content_digest: digest.ok_or_else(Self::invalid)?,
            ..Default::default()
        }))
    }

    pub(super) fn invalid() -> ConnectError {
        ConnectError::internal("native metadata source has an invalid shape")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_projection_admits_and_preserves_decoded_characters() {
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        assert_eq!(
            SourceProjection::text(WireText::Utf8("été"), &mut budget).unwrap(),
            ControlFlow::Continue("été".to_owned())
        );
        assert_eq!(
            SourceProjection::decimal(
                WireNode::Text(WireText::Utf8("18446744073709551615")),
                &budget
            )
            .unwrap(),
            ControlFlow::Continue(u64::MAX)
        );
        assert!(
            SourceProjection::decimal(
                WireNode::Text(WireText::Utf8("18446744073709551616")),
                &budget
            )
            .is_err()
        );
    }

    #[test]
    fn prior_typed_stop_remains_a_metadata_text_stop() {
        let bounds = precision_resource_bounds::ResourceBounds::builder()
            .pass_memory_bytes(0)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                SourceProjection::text(WireText::Utf8("source"), &mut budget),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::other("original source stop"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(cause)) = outcome else {
            panic!("original source stop was not returned")
        };
        assert_eq!(cause.to_string(), "original source stop");
        assert!(context.resources().validate_publication().is_ok());
    }

    #[test]
    fn metadata_text_refuses_inaccurate_decoded_lengths() {
        #[derive(Debug)]
        struct IncorrectLength(usize);
        impl precision_wire_model::WireCharacters for IncorrectLength {
            fn utf8_len(&self) -> usize {
                self.0
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('é')
            }
        }
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        for length in [1, 3] {
            assert!(SourceProjection::text(
                WireText::Characters(&IncorrectLength(length)),
                &mut budget,
            ).is_err());
        }
    }

    #[test]
    fn metadata_members_keep_the_first_consumer_failure() {
        #[derive(Debug)]
        struct Members;
        impl precision_wire_model::WireObject for Members {
            fn visit_members(
                &self,
                visitor: &mut precision_wire_model::MemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("first"), WireNode::Unsigned(1))?;
                visitor(WireText::Utf8("second"), WireNode::Unsigned(2))
            }
        }
        let mut visits = 0;
        let cause = SourceProjection::members(WireNode::Object(&Members), &mut |_, _| {
            visits += 1;
            Err(ConnectError::internal("first consumer failure"))
        })
        .unwrap_err();
        assert_eq!(visits, 1);
        assert!(cause.to_string().contains("first consumer failure"));
    }

    #[test]
    fn metadata_object_uses_the_original_source_account() {
        #[derive(Debug)]
        struct Object;
        impl precision_wire_model::WireValue for Object {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl precision_wire_model::WireObject for Object {
            fn visit_members(
                &self,
                visitor: &mut precision_wire_model::MemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("field"), WireNode::Unsigned(1))
            }
        }
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let document = precision_project_format::SourceDocument::parse(b"null", &memory).unwrap();
        let mut visits = 0;
        let outcome = document
            .project(&mut |context, _| {
                let before = memory.retained_bytes();
                let projected = SourceProjection::object_in(context, &Object, &mut |_, _| {
                    assert!(memory.retained_bytes() > before);
                    visits += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap();
                assert!(projected.is_continue());
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(outcome, precision_wire_model::Projection::Completed);
        assert_eq!(visits, 1);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn provider_projection_preserves_actual_descriptor_fields() {
        use precision_reproducibility::{
            ArtifactIdentity, FrozenInputIdentity, ProviderConfiguration, ProviderDescriptor,
            ProviderName, ProviderVersion,
        };
        let provider = ProviderDescriptor::builder()
            .name(ProviderName::new("loader").unwrap())
            .version(ProviderVersion::new("2").unwrap())
            .artifact(ArtifactIdentity::new("artifact").unwrap())
            .configuration(ProviderConfiguration::of_configuration(b"configuration"))
            .frozen_inputs(vec![FrozenInputIdentity::of_content(b"input")])
            .build();
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        let source_bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&source_bounds);
        let document = precision_project_format::SourceDocument::parse(b"null", &memory).unwrap();
        let mut projected = None;
        let outcome = document
            .project(&mut |source_context, _| {
                precision_wire_model::project(&provider, &mut |node| {
                    projected = Some(SourceProjection::provider_with_context(
                        Some(source_context),
                        node,
                        &mut budget,
                    ));
                    ControlFlow::Continue(())
                })
                .unwrap();
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(outcome, precision_wire_model::Projection::Completed);
        let ControlFlow::Continue(projected) = projected.unwrap().unwrap() else {
            panic!("provider projection stopped")
        };
        assert_eq!(projected.name, "loader");
        assert_eq!(projected.version, "2");
        assert_eq!(projected.artifact, "artifact");
        assert_eq!(
            projected.configuration,
            provider.configuration.identity().to_string()
        );
        assert_eq!(
            projected.frozen_inputs,
            [provider.frozen_inputs[0].identity().to_string()]
        );
        assert!(projected.declared_semantics.is_none());
    }

    #[test]
    fn retention_state_uses_observed_hold_figures() {
        let state = precision_journal::NamespaceState::Pending {
            cause: precision_journal::PendingCause::RetentionBound {
                limit: precision_journal::RetentionLimit::PassMemory,
            },
        };
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        let mut projected = None;
        let source_bounds = precision_resource_bounds::ResourceBounds::default();
        let source_memory = precision_resource_bounds::ScopedMemory::new(&source_bounds);
        let document =
            precision_project_format::SourceDocument::parse(b"null", &source_memory).unwrap();
        let outcome = document
            .project(&mut |source_context, _| {
                precision_wire_model::project(&state, &mut |node| {
                    projected = Some(SourceProjection::state(
                        source_context,
                        node,
                        &mut budget,
                        &mut |limit| {
                            Ok(ControlFlow::Continue(precision_journal::RetentionHold {
                                limit,
                                limit_value: 64,
                                measure: 128,
                            }))
                        },
                    ));
                    ControlFlow::Continue(())
                })
                .unwrap();
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(outcome, precision_wire_model::Projection::Completed);
        let ControlFlow::Continue(projected) = projected.unwrap().unwrap() else {
            panic!("state projection stopped")
        };
        let Some(wire::native_namespace_state::State::Pending(pending)) = projected.state else {
            panic!("pending state missing")
        };
        let Some(wire::native_pending_cause::Cause::RetentionBound(hold)) = pending.cause else {
            panic!("retention cause missing")
        };
        assert_eq!(hold.bound, "pass_memory");
        assert_eq!((hold.limit, hold.measure), (64, 128));
    }
}
