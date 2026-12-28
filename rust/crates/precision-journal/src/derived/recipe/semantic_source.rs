use std::cell::Cell;
use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_project_format::{EmissionMode, HashSink, emit_scoped};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceAdmission, ResourceBound};
use precision_wire_model::{
    MemberVisitor, NodeVisitor, RepresentedMemberVisitor, RepresentedValue, WireNode, WireObject,
    WireSequence, WireText, WireValue, project,
};

use super::ResourceMembers;
use crate::derived::DerivedError;
use crate::derived::constants::SEMANTIC_NAMESPACE_DOMAIN;
use crate::derived::storage::stored_row::row_failure;

// Hash state, semantic/provider wrappers and live field/failure/selection slots.
const SEMANTIC_SOURCE_BYTES: u64 = (size_of::<HashSink>()
    + size_of::<NamespaceSource<'_>>()
    + size_of::<SemanticSource<'_>>()
    + size_of::<ProviderSource<'_>>()
    + size_of::<ExactSource<'_>>()
    + size_of::<Cell<Option<SemanticFieldError>>>()
    + size_of::<RepresentedValue<'_>>()
    + size_of::<RepresentedValue<'_>>()
    + size_of::<(&SemanticSource<'_>, &dyn WireValue)>()
    + size_of::<&ProviderSource<'_>>()
    + size_of::<Result<precision_wire_model::Projection, precision_wire_model::ProjectionError>>()
    + size_of::<(WireNode<'_>, WireText<'_>, &str, bool, bool)>())
    as u64;

/// Hashes a validated recipe's semantic fields without constructing its historical metadata.
///
/// # Errors
/// Original admission, semantic field or canonical emission refusal.
pub(crate) fn namespace_of_source(
    recipe: WireNode<'_>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<(), NamespaceId>, DerivedError> {
    namespace_with_capture(recipe, memory, None)
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct RecipeNamespaceFacts {
    pub(crate) namespace: NamespaceId,
    pub(crate) bounds: ResourceMembers,
}

/// Collects resource membership during the same canonical emission that identifies the recipe.
#[cfg(test)]
pub(crate) fn namespace_facts_from_source(
    recipe: WireNode<'_>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<(), RecipeNamespaceFacts>, DerivedError> {
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<BoundsCapture>(),
            size_of::<BoundsSource<'_>>(),
            size_of::<RepresentedValue<'_>>(),
            size_of::<(&SemanticSource<'_>, &dyn WireValue, &BoundsCapture)>(),
            size_of::<(&BoundsSource<'_>, &mut RepresentedMemberVisitor<'_>)>(),
            size_of::<
                Result<
                    ControlFlow<(), Option<ResourceBound>>,
                    precision_wire_model::ProjectionError,
                >,
            >(),
            size_of::<Result<ControlFlow<(), RecipeNamespaceFacts>, DerivedError>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let admission = memory.reserve(bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _capture = admission.map_err(Into::<DerivedError>::into)?;
    let capture = BoundsCapture::default();
    let ControlFlow::Continue(namespace) = namespace_with_capture(recipe, memory, Some(&capture))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if !capture.complete.get() {
        return Err(row_failure(SemanticFieldError::Missing { field: "bounds" }));
    }
    Ok(ControlFlow::Continue(RecipeNamespaceFacts {
        namespace,
        bounds: capture.members.get(),
    }))
}

fn namespace_with_capture(
    recipe: WireNode<'_>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    bounds: Option<&BoundsCapture>,
) -> Result<ControlFlow<(), NamespaceId>, DerivedError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _reservation = memory.reserve(SEMANTIC_SOURCE_BYTES).map_err(Into::into)?;
    let WireNode::Object(recipe) = recipe else {
        return Err(row_failure(SemanticFieldError::NotObject {
            field: "recipe",
        }));
    };
    let failure = Cell::new(None);
    let source = NamespaceSource {
        semantic: SemanticSource {
            recipe,
            failure: &failure,
            bounds,
        },
    };
    let mut hash = HashSink::new();
    let emitted = emit_scoped(&source, EmissionMode::Identity, &mut hash);
    if let Some(cause) = failure.get() {
        return Err(match cause {
            SemanticFieldError::Projection(source) => source.into(),
            cause => row_failure(cause),
        });
    }
    match emitted {
        Ok(()) => Ok(ControlFlow::Continue(NamespaceId::new(hash.finish()))),
        Err(precision_project_format::EmissionError::Stopped) => {
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                Ok(ControlFlow::Break(()))
            } else {
                Err(row_failure(
                    precision_project_format::EmissionError::Stopped,
                ))
            }
        }
        Err(source) => Err(row_failure(source)),
    }
}

#[derive(Debug)]
struct NamespaceSource<'node> {
    semantic: SemanticSource<'node>,
}

impl WireValue for NamespaceSource<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for NamespaceSource<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(WireText::Utf8(SEMANTIC_NAMESPACE_DOMAIN)))?;
        visitor(WireNode::Object(&self.semantic))
    }
}

#[derive(Debug)]
struct SemanticSource<'node> {
    recipe: &'node dyn WireObject,
    failure: &'node Cell<Option<SemanticFieldError>>,
    bounds: Option<&'node BoundsCapture>,
}

impl WireObject for SemanticSource<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            project_member(value, self.failure, &mut |node| visitor(name, node))
        })
    }

    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        self.recipe.visit_represented_members(&mut |name, value| {
            if checked_equals(name, "request", self.failure)? {
                let input = |visit: &mut NodeVisitor<'_>| {
                    project_member(value, self.failure, &mut |node| match node {
                        WireNode::Object(request) => field(request, "input", self.failure, visit),
                        _ => fail(
                            self.failure,
                            SemanticFieldError::NotObject { field: "request" },
                        ),
                    })
                };
                visitor(WireText::Utf8("input"), &RepresentedValue::new(&input))?;
                visitor(name, value)
            } else if let Some(capture) = self.bounds
                && checked_equals(name, "bounds", self.failure)?
            {
                let bounds = |visit: &mut NodeVisitor<'_>| {
                    project_member(value, self.failure, &mut |node| match node {
                        WireNode::Object(object) => visit(WireNode::Object(&BoundsSource {
                            object,
                            capture,
                            failure: self.failure,
                        })),
                        _ => fail(
                            self.failure,
                            SemanticFieldError::NotObject { field: "bounds" },
                        ),
                    })
                };
                visitor(name, &RepresentedValue::new(&bounds))
            } else if matches_any(
                name,
                &["stage", "mapping", "bounds", "qualification", "scope"],
                self.failure,
            )? {
                visitor(name, value)
            } else if matches_any(name, &["load_origin", "decoder", "metadata"], self.failure)? {
                let provider = |visit: &mut NodeVisitor<'_>| {
                    project_member(value, self.failure, &mut |node| match node {
                        WireNode::Null => visit(WireNode::Null),
                        WireNode::Object(descriptor) => visit(WireNode::Object(&ProviderSource {
                            descriptor,
                            failure: self.failure,
                        })),
                        _ => fail(
                            self.failure,
                            SemanticFieldError::NotObject { field: "provider" },
                        ),
                    })
                };
                visitor(name, &RepresentedValue::new(&provider))
            } else {
                ControlFlow::Continue(())
            }
        })
    }
}

#[derive(Debug, Default)]
struct BoundsCapture {
    members: Cell<ResourceMembers>,
    complete: Cell<bool>,
}

#[derive(Debug)]
struct BoundsSource<'node> {
    object: &'node dyn WireObject,
    capture: &'node BoundsCapture,
    failure: &'node Cell<Option<SemanticFieldError>>,
}

impl WireObject for BoundsSource<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            project_member(value, self.failure, &mut |node| visitor(name, node))
        })
    }

    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        let flow = self.object.visit_represented_members(&mut |name, value| {
            if !self.capture.complete.get() {
                let bound = match ResourceBound::from_wire_name(name) {
                    Ok(ControlFlow::Continue(Some(bound))) => bound,
                    Ok(ControlFlow::Continue(None)) => {
                        return fail(
                            self.failure,
                            SemanticFieldError::UnknownBound {
                                decoded_bytes: name.utf8_len(),
                            },
                        );
                    }
                    Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                    Err(source) => {
                        return fail(self.failure, SemanticFieldError::Projection(source));
                    }
                };
                let mut members = self.capture.members.get();
                members.insert(bound);
                self.capture.members.set(members);
            }
            visitor(name, value)
        });
        if flow.is_continue() {
            self.capture.complete.set(true);
        }
        flow
    }
}

#[derive(Debug)]
struct ProviderSource<'node> {
    descriptor: &'node dyn WireObject,
    failure: &'node Cell<Option<SemanticFieldError>>,
}

impl WireObject for ProviderSource<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            project_member(value, self.failure, &mut |node| visitor(name, node))
        })
    }

    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        self.descriptor
            .visit_represented_members(&mut |name, value| {
                if matches_any(
                    name,
                    &[
                        "name",
                        "configuration",
                        "frozen_inputs",
                        "declared_semantics",
                    ],
                    self.failure,
                )? {
                    visitor(name, value)
                } else {
                    ControlFlow::Continue(())
                }
            })?;
        let exact = |visit: &mut NodeVisitor<'_>| {
            let mut undeclared = false;
            field(
                self.descriptor,
                "declared_semantics",
                self.failure,
                &mut |value| {
                    undeclared = matches!(value, WireNode::Null);
                    ControlFlow::Continue(())
                },
            )?;
            if undeclared {
                visit(WireNode::Sequence(&ExactSource {
                    descriptor: self.descriptor,
                    failure: self.failure,
                }))
            } else {
                visit(WireNode::Null)
            }
        };
        visitor(WireText::Utf8("exact"), &RepresentedValue::new(&exact))
    }
}

#[derive(Debug)]
struct ExactSource<'node> {
    descriptor: &'node dyn WireObject,
    failure: &'node Cell<Option<SemanticFieldError>>,
}

impl WireSequence for ExactSource<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        field(self.descriptor, "version", self.failure, visitor)?;
        field(self.descriptor, "artifact", self.failure, visitor)
    }
}

fn field(
    object: &dyn WireObject,
    expected: &'static str,
    failure: &Cell<Option<SemanticFieldError>>,
    visitor: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    let mut found = false;
    object.visit_represented_members(&mut |name, value| {
        if checked_equals(name, expected, failure)? {
            found = true;
            project_member(value, failure, visitor)
        } else {
            ControlFlow::Continue(())
        }
    })?;
    if found {
        ControlFlow::Continue(())
    } else {
        fail(failure, SemanticFieldError::Missing { field: expected })
    }
}

fn project_member(
    value: &dyn WireValue,
    failure: &Cell<Option<SemanticFieldError>>,
    visitor: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    match project(value, visitor) {
        Ok(projected) => projected.into(),
        Err(source) => fail(failure, SemanticFieldError::Projection(source)),
    }
}

fn matches_any(
    name: WireText<'_>,
    fields: &[&str],
    failure: &Cell<Option<SemanticFieldError>>,
) -> ControlFlow<(), bool> {
    for field in fields {
        if checked_equals(name, field, failure)? {
            return ControlFlow::Continue(true);
        }
    }
    ControlFlow::Continue(false)
}

fn checked_equals(
    name: WireText<'_>,
    expected: &str,
    failure: &Cell<Option<SemanticFieldError>>,
) -> ControlFlow<(), bool> {
    match name.try_equals(expected) {
        Ok(flow) => flow,
        Err(source) => {
            fail(failure, SemanticFieldError::Projection(source)).map_continue(|()| false)
        }
    }
}

fn fail(failure: &Cell<Option<SemanticFieldError>>, cause: SemanticFieldError) -> ControlFlow<()> {
    if failure.get().is_none() {
        failure.set(Some(cause));
    }
    ControlFlow::Break(())
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
enum SemanticFieldError {
    #[error("semantic field projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    #[error("validated semantic field {field} is not an object")]
    NotObject { field: &'static str },
    #[error("validated semantic source omitted {field}")]
    Missing { field: &'static str },
    #[error("validated identity bounds contain an unknown {decoded_bytes}-byte name")]
    UnknownBound { decoded_bytes: usize },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derived::DerivedRecipe;
    use crate::derived::storage::stored_row::with_row;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn semantic_name_scans_leave_the_values_unopened() {
        #[derive(Debug)]
        struct Unopened;

        impl WireValue for Unopened {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                panic!("a represented name scan must leave its value unopened");
            }
        }

        #[derive(Debug)]
        struct Names(&'static [&'static str]);

        impl WireObject for Names {
            fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("semantic name selection must use the represented stream");
            }

            fn visit_represented_members(
                &self,
                visitor: &mut RepresentedMemberVisitor<'_>,
            ) -> ControlFlow<()> {
                for name in self.0 {
                    visitor(WireText::Utf8(name), &Unopened)?;
                }
                ControlFlow::Continue(())
            }
        }

        let failure = Cell::new(None);
        let recipe = Names(&["request", "decoder", "artifact", "metadata"]);
        let descriptor = Names(&["name", "declared_semantics", "version", "artifact"]);
        let semantic = SemanticSource {
            recipe: &recipe,
            failure: &failure,
            bounds: None,
        };
        let provider = ProviderSource {
            descriptor: &descriptor,
            failure: &failure,
        };
        for (object, expected) in [
            (
                &semantic as &dyn WireObject,
                &["input", "request", "decoder", "metadata"][..],
            ),
            (
                &provider as &dyn WireObject,
                &["name", "declared_semantics", "exact"][..],
            ),
        ] {
            let mut names = expected.iter();
            let outcome = object.visit_represented_members(&mut |name, _| {
                assert_eq!(
                    name.try_equals(names.next().expect("one expected name"))
                        .unwrap(),
                    ControlFlow::Continue(true)
                );
                ControlFlow::Continue(())
            });
            assert_eq!(outcome, ControlFlow::Continue(()));
            assert!(names.next().is_none());
        }
        assert!(failure.get().is_none());
    }

    #[test]
    fn semantic_name_failure_preserves_the_producer_protocol_cause() {
        #[derive(Debug)]
        struct InterruptedName;
        impl precision_wire_model::WireCharacters for InterruptedName {
            fn utf8_len(&self) -> usize {
                7
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('r')?;
                ControlFlow::Break(())
            }
        }
        let failure = Cell::new(None);
        assert!(
            checked_equals(WireText::Characters(&InterruptedName), "request", &failure).is_break()
        );
        assert!(matches!(
            failure.get(),
            Some(SemanticFieldError::Projection(
                precision_wire_model::ProjectionError::ProducerStopped
            ))
        ));
    }

    #[test]
    fn borrowed_semantics_match_complete_owned_recipes_and_provider_variants() {
        let mut recipe =
            crate::derived::tests::support::stored_header_with_frozen_inputs(1_000).recipe;
        for declared in [false, true] {
            recipe.load_origin.declared_semantics =
                declared.then(|| recipe.load_origin.version.clone());
            recipe.decoder.declared_semantics = declared.then(|| recipe.decoder.version.clone());
            for metadata in [false, true] {
                recipe.metadata = metadata.then(|| recipe.decoder.clone());
                let expected = recipe.namespace().unwrap();
                let bytes = precision_project_format::encode_record(&recipe).unwrap();
                assert!(bytes.len() > 16 * 1024);
                let bounds = ResourceBounds::builder()
                    .pass_memory_bytes(16 * 1024)
                    .build();
                let memory = ScopedMemory::new(&bounds);
                let allocation = allocation_counter::measure(|| {
                    let mut actual = None;
                    with_row::<DerivedRecipe, DerivedError>(&bytes, &memory, |_, value| {
                        project(value, &mut |node| {
                            actual = Some(namespace_of_source(node, &memory));
                            ControlFlow::Continue(())
                        })
                        .map_err(row_failure)?;
                        Ok(ControlFlow::Continue(()))
                    })
                    .unwrap()
                    .continue_value()
                    .expect("stored recipe projection must complete")
                    .unwrap();
                    assert_eq!(actual.unwrap().unwrap().continue_value(), Some(expected));
                });
                assert!(
                    allocation.bytes_max <= bounds.limit(ResourceBound::PassMemory),
                    "{allocation:?}"
                );
                assert_eq!(memory.retained_bytes(), 0);
                eprintln!(
                    "declared={declared} metadata={metadata} semantic_allocation_peak_bytes={} semantic_projection_bytes={SEMANTIC_SOURCE_BYTES}",
                    allocation.bytes_max
                );
            }
        }
    }

    #[test]
    fn semantic_hash_admission_precedes_its_projection_and_retains_exact_capacity() {
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(SEMANTIC_SOURCE_BYTES - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        project(&recipe, &mut |node| {
            assert!(matches!(namespace_of_source(node, &memory),
                Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit, attempted,
                })) if limit == SEMANTIC_SOURCE_BYTES - 1 && attempted == SEMANTIC_SOURCE_BYTES));
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(memory.retained_bytes(), 0);
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(SEMANTIC_SOURCE_BYTES)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let expected = recipe.namespace().unwrap();
        project(&recipe, &mut |node| {
            assert_eq!(
                namespace_of_source(node, &memory).unwrap().continue_value(),
                Some(expected)
            );
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(memory.retained_bytes(), 0);
    }
}
