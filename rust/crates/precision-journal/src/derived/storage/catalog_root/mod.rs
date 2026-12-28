use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

use super::stored_row::with_row;
use crate::Sequence;

mod canonical;
mod reserved;

pub(crate) use reserved::ReservedCatalogRoot;
pub(in crate::derived::storage) use reserved::{CompactCatalogRoot, SmallCatalogRoot};

/// Initial JSON syntax refusal from the selected stored root read.
pub(crate) fn is_stored_root_syntax_failure(source: &crate::JournalError) -> bool {
    use precision_project_format::{SourceError, StoredRootError};

    matches!(
        source,
        crate::JournalError::Derived(crate::DerivedError::StoredSource(StoredRootError::Source {
            source: SourceError::Lexical { .. } | SourceError::Grammar(_)
        }))
    )
}

/// Root row of the derived catalog: the identities, the namespace count and the cumulative row bytes.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = CatalogRootView)]
#[wire_source(error = CatalogRootSourceError, constructed)]
pub(crate) struct CatalogRoot {
    /// Unique actual store reconstruction identity.
    pub(crate) incarnation: InputIdentity,
    /// Checked coherent derived revision.
    pub(crate) revision: Sequence,
    /// Number of routed logical namespaces, independent of their retained production count.
    pub(crate) namespace_count: u64,
    /// Namespace metadata/item/index and route/loss/fence bytes, including sealed family retention.
    pub(crate) cumulative_bytes: u64,
}

impl CatalogRoot {
    /// The same root shape with its variable counters at their minimum encoding.
    pub(crate) const fn without_counters(&self) -> Self {
        Self {
            incarnation: self.incarnation,
            revision: Sequence::new(0),
            namespace_count: 0,
            cumulative_bytes: 0,
        }
    }

    /// Fixed scalar root, charged before source validation and retained projection.
    ///
    /// # Errors
    /// Whole-open root admission, canonical source and scalar projection failures.
    pub(super) fn decode(
        bytes: &[u8],
        bounds: &precision_resource_bounds::ResourceBounds,
    ) -> Result<std::ops::ControlFlow<(), Self>, crate::DerivedError> {
        use precision_resource_bounds::ScopedMemory;

        let memory = ScopedMemory::new(bounds);
        let _result = memory.reserve(size_of::<Self>() as u64)?;
        project_source(bytes, &memory)
    }
}

/// Canonical source projection on the caller's fixed result admission.
fn project_source<A>(
    bytes: &[u8],
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
) -> Result<std::ops::ControlFlow<(), CatalogRoot>, crate::DerivedError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    if canonical::fits_literal(bytes) {
        if precision_wire_model::projection_checkpoint()
            .map_err(crate::DerivedError::from)?
            .is_break()
        {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let document = precision_project_format::SourceDocument::parse(bytes, memory);
        if precision_wire_model::projection_checkpoint()
            .map_err(crate::DerivedError::from)?
            .is_break()
        {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let _ = document.map_err(super::stored_row::source_failure)?;
        let std::ops::ControlFlow::Continue(literal) = project_literal(bytes, memory)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if let Some(root) = literal {
            return Ok(std::ops::ControlFlow::Continue(root));
        }
    }
    // The complete model lends a projected value while the callback builds
    // its result. The literal parser constructs only the returned root.
    let transient = memory.reserve(size_of::<CatalogRoot>() as u64);
    if precision_wire_model::projection_checkpoint()
        .map_err(crate::DerivedError::from)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let _transient = transient.map_err(Into::<crate::DerivedError>::into)?;
    let mut root = None;
    let outcome = with_row::<CatalogRoot, crate::DerivedError>(bytes, memory, |context, value| {
        match project_root(context, value)? {
            std::ops::ControlFlow::Continue(value) => {
                root = Some(value);
                Ok(std::ops::ControlFlow::Continue(()))
            }
            std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
        }
    })?;
    let std::ops::ControlFlow::Continue(outcome) = outcome else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    outcome?;
    root.map(std::ops::ControlFlow::Continue)
        .ok_or(crate::DerivedError::NonCanonical)
}

fn project_source_checked<A>(
    bytes: &[u8],
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), crate::JournalError>,
    output: &mut precision_resource_bounds::MemoryReservation<'_, '_, A>,
    report_checkpoint: &mut dyn FnMut(crate::JournalError),
) -> Result<std::ops::ControlFlow<(), CatalogRoot>, crate::JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    use std::ops::ControlFlow;

    let short_source = canonical::fits_literal(bytes);
    if short_source {
        let check = || match crate::derived::checked_checkpoint(&mut || checkpoint()) {
            Ok(ControlFlow::Continue(())) => Ok(()),
            Ok(ControlFlow::Break(())) => Err(()),
            Err(source) => {
                report_checkpoint(source);
                Err(())
            }
        };
        // The result reservation already owns the one scalar root being constructed.
        let parse_bytes = literal_scratch_bytes();
        let check_bytes = canonical::checked_lexical_workspace_bytes() + size_of_val(&check);
        let workspace = parse_bytes.max(check_bytes) as u64;
        let admitted = output.grow(workspace);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(Into::<crate::DerivedError>::into)?;
        let literal = canonical::parse(bytes);
        if literal.is_some() {
            let checked = canonical::check_literal(bytes, check).map_err(|source| {
                super::stored_row::source_failure(precision_project_format::SourceError::<
                    A::Error,
                    std::convert::Infallible,
                >::Lexical {
                    offset: source.offset(),
                    source,
                })
            })?;
            if checked.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        let released = output.shrink(workspace);
        debug_assert!(released);
        if let Some(root) = literal {
            return Ok(ControlFlow::Continue(root));
        }
    }

    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let projected_bytes = memory.checked_bytes(
        size_of::<Option<CatalogRoot>>() as u64,
        size_of::<ControlFlow<(), CatalogRoot>>() as u64,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let projected = memory.reserve(projected_bytes.map_err(Into::<crate::DerivedError>::into)?);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _projected = projected.map_err(Into::<crate::DerivedError>::into)?;
    if short_source {
        let document =
            precision_project_format::SourceDocument::parse_checked(bytes, memory, checkpoint)
                .map_err(|source| match source.separate_checkpoint() {
                    Err((_, cause)) => cause,
                    Ok(source) => {
                        crate::JournalError::from(super::stored_row::source_failure(source))
                    }
                });
        if document?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    let mut root = None;
    let outcome = super::stored_row::with_row_checked::<CatalogRoot, A, crate::DerivedError>(
        bytes,
        memory,
        checkpoint,
        |context, value| match project_root(context, value)? {
            std::ops::ControlFlow::Continue(value) => {
                root = Some(value);
                Ok(std::ops::ControlFlow::Continue(()))
            }
            std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
        },
    )?;
    let std::ops::ControlFlow::Continue(outcome) = outcome else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    outcome?;
    root.map(std::ops::ControlFlow::Continue)
        .ok_or_else(|| crate::DerivedError::NonCanonical.into())
}

/// Admits bounded scalar parsing on the original account before attempting the compact spelling.
fn project_literal<A>(
    bytes: &[u8],
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
) -> Result<std::ops::ControlFlow<(), Option<CatalogRoot>>, crate::DerivedError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    use std::ops::ControlFlow;

    if precision_wire_model::projection_checkpoint()
        .map_err(crate::DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame_bytes = (literal_scratch_bytes()
        + size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>())
        as u64;
    let frame = memory.reserve(frame_bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(crate::DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<crate::DerivedError>::into)?;
    Ok(ControlFlow::Continue(canonical::parse(bytes)))
}

const fn literal_scratch_bytes() -> usize {
    size_of::<Option<CatalogRoot>>() - size_of::<CatalogRoot>()
        + size_of::<Option<(u64, &[u8])>>()
        + size_of::<Option<InputIdentity>>()
        + size_of::<(&[u8; precision_binary_model::SHA256_HEX_CHARS], &[u8])>()
        + size_of::<precision_binary_model::InputIdentityParseError>()
}

fn project_root(
    context: &precision_wire_model::SourceContext<'_>,
    value: &dyn precision_wire_model::WireValue,
) -> Result<std::ops::ControlFlow<(), CatalogRoot>, crate::DerivedError> {
    use precision_wire_model::{
        ModelOperation, Projection, SourceConstruction, SourceNode, WireNode,
    };
    use std::ops::ControlFlow;
    let (mut incarnation, mut revision, mut namespace_count, mut cumulative_bytes) =
        (None, None, None, None);
    let projection = precision_wire_model::try_project(value, &mut |node| {
        if let WireNode::Object(object) = node {
            let members = precision_wire_model::try_visit_members(object, &mut |name, member| {
                let ControlFlow::Continue(is_incarnation) = name
                    .try_equals_in("incarnation", context)
                    .map_err(crate::DerivedError::from)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if is_incarnation && let WireNode::Text(text) = member {
                    let ControlFlow::Continue(parsed) =
                        InputIdentity::parse_source_text_in(text, context)
                            .map_err(super::stored_row::field_failure::identity)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    incarnation = Some(parsed);
                } else {
                    let ControlFlow::Continue(is_revision) = name
                        .try_equals_in("revision", context)
                        .map_err(crate::DerivedError::from)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    if is_revision && let WireNode::Text(text) = member {
                        let ControlFlow::Continue(parsed) = Sequence::construct_direct(
                            &ModelOperation::raw(context),
                            SourceNode::Text(text),
                        )
                        .map_err(super::stored_row::field_failure::decimal)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        revision = Some(parsed);
                    } else {
                        let ControlFlow::Continue(is_namespace_count) = name
                            .try_equals_in("namespace_count", context)
                            .map_err(crate::DerivedError::from)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        if is_namespace_count && let WireNode::Unsigned(count) = member {
                            namespace_count = Some(count);
                        } else {
                            let ControlFlow::Continue(is_cumulative_bytes) = name
                                .try_equals_in("cumulative_bytes", context)
                                .map_err(crate::DerivedError::from)?
                            else {
                                return Ok(ControlFlow::Break(()));
                            };
                            if is_cumulative_bytes && let WireNode::Unsigned(count) = member {
                                cumulative_bytes = Some(count);
                            }
                        }
                    }
                }
                Ok::<_, crate::DerivedError>(ControlFlow::Continue(()))
            })
            .map_err(crate::derived::error::projection_failure)?;
            if members == Projection::Stopped {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok::<_, crate::DerivedError>(ControlFlow::Continue(()))
    })
    .map_err(crate::derived::error::projection_failure)?;
    if projection == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(CatalogRoot {
        incarnation: incarnation.ok_or(crate::DerivedError::NonCanonical)?,
        revision: revision.ok_or(crate::DerivedError::NonCanonical)?,
        namespace_count: namespace_count.ok_or(crate::DerivedError::NonCanonical)?,
        cumulative_bytes: cumulative_bytes.ok_or(crate::DerivedError::NonCanonical)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::SourceAccount;
    use super::CatalogRoot;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn a_root_producer_that_delivers_nothing_keeps_its_protocol_failure() {
        use precision_wire_model::{NodeVisitor, ProjectionError, WireValue};
        use std::ops::ControlFlow;

        #[derive(Debug)]
        struct ZeroRoot;
        impl WireValue for ZeroRoot {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }
        assert!(matches!(
            super::project_root(
                &precision_wire_model::SourceContext::charged(&SourceAccount),
                &ZeroRoot
            ),
            Err(crate::DerivedError::Projection(ProjectionError::ZeroRoot))
        ));
    }

    #[test]
    fn interrupted_identity_producer_is_not_stored_row_damage() {
        use precision_wire_model::{
            CharacterVisitor, MemberVisitor, NodeVisitor, WireCharacters, WireNode, WireObject,
            WireText, WireValue,
        };
        use std::ops::ControlFlow;

        #[derive(Debug)]
        struct InterruptedIdentity;
        impl WireCharacters for InterruptedIdentity {
            fn utf8_len(&self) -> usize {
                64
            }
            fn visit_characters(&self, _: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Break(())
            }
        }
        impl WireValue for InterruptedIdentity {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for InterruptedIdentity {
            fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                visitor(
                    WireText::Utf8("incarnation"),
                    WireNode::Text(WireText::Characters(self)),
                )
            }
        }
        let failure = super::project_root(
            &precision_wire_model::SourceContext::charged(&SourceAccount),
            &InterruptedIdentity,
        )
        .unwrap_err();
        assert!(
            matches!(
                &failure,
                crate::DerivedError::Projection(
                    precision_wire_model::ProjectionError::ProducerStopped
                )
            ),
            "{failure:?}"
        );
        assert!(failure.is_resource_refusal());
    }

    #[test]
    fn interrupted_decimal_producer_is_not_stored_row_damage() {
        use precision_wire_model::{
            CharacterVisitor, MemberVisitor, NodeVisitor, WireCharacters, WireNode, WireObject,
            WireText, WireValue,
        };
        use std::ops::ControlFlow;

        #[derive(Debug)]
        struct InterruptedDecimal;
        impl WireCharacters for InterruptedDecimal {
            fn utf8_len(&self) -> usize {
                1
            }
            fn visit_characters(&self, _: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Break(())
            }
        }
        impl WireValue for InterruptedDecimal {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for InterruptedDecimal {
            fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                visitor(
                    WireText::Utf8("revision"),
                    WireNode::Text(WireText::Characters(self)),
                )
            }
        }
        let failure = super::project_root(
            &precision_wire_model::SourceContext::charged(&SourceAccount),
            &InterruptedDecimal,
        )
        .unwrap_err();
        assert!(matches!(
            &failure,
            crate::DerivedError::DecimalSource(
                precision_decimal_integer::DecimalSourceError::ProducerStopped
            )
        ));
        assert!(failure.is_resource_refusal());
    }

    #[test]
    fn root_projection_preserves_the_first_field_failure_when_a_producer_ignores_stop() {
        use precision_wire_model::{
            MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue,
        };
        use std::cell::Cell;
        use std::ops::ControlFlow;

        #[derive(Debug)]
        struct IgnoredStop<'a>(&'a Cell<usize>);
        impl WireValue for IgnoredStop<'_> {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for IgnoredStop<'_> {
            fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                let _ = visitor(
                    WireText::Utf8("incarnation"),
                    WireNode::Text(WireText::Utf8("invalid")),
                );
                self.0.set(self.0.get() + 1);
                let _ = visitor(WireText::Utf8("namespace_count"), WireNode::Unsigned(1));
                ControlFlow::Continue(())
            }
        }
        let attempted = Cell::new(0);
        let failure = super::project_root(
            &precision_wire_model::SourceContext::charged(&SourceAccount),
            &IgnoredStop(&attempted),
        )
        .unwrap_err();
        assert!(matches!(failure, crate::DerivedError::StoredRow(_)));
        assert_eq!(attempted.get(), 1);
    }

    #[test]
    fn fixed_scalar_projection_preserves_the_complete_canonical_root() {
        let root = CatalogRoot {
            incarnation: precision_binary_model::InputIdentity::of_content(b"root"),
            revision: crate::Sequence::new(u64::MAX),
            namespace_count: 9_007_199_254_740_991,
            cumulative_bytes: 9_007_199_254_740_991,
        };
        let bytes = precision_project_format::encode_record(&root).unwrap();
        assert_eq!(
            CatalogRoot::decode(&bytes, &ResourceBounds::default()).unwrap(),
            std::ops::ControlFlow::Continue(root)
        );
    }

    #[test]
    fn the_root_minimum_is_admitted_before_malformed_source_is_examined() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(1).build();
        let failure = CatalogRoot::decode(b"{", &bounds).unwrap_err();
        assert!(
            matches!(failure, crate::DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: 1, attempted,
        }) if attempted == size_of::<CatalogRoot>() as u64)
        );
    }

    #[test]
    fn malformed_root_strings_are_refused_through_the_bounded_source() {
        let bytes = format!(
            "{{\"incarnation\":\"{}\",\"revision\":\"0\",\"namespace_count\":0,\"cumulative_bytes\":0}}",
            "a".repeat(1_000_000)
        );
        assert!(matches!(
            CatalogRoot::decode(bytes.as_bytes(), &ResourceBounds::default()),
            Err(crate::DerivedError::StoredRow(_))
        ));
    }
}
