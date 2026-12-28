use std::{cell::RefCell, convert::Infallible, fmt, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_project_format::{EmissionMode, HashSink, emit_scoped_checked};
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    NodeVisitor, TypedFailureBoundaryError, TypedFailureCapture, WireValue, checked_workspace_size,
    with_typed_failure_scope,
};

use super::DerivedRecipe;
use crate::derived::storage::hash_stored_bytes;
use crate::{DerivedError, JournalError};

/// A validated recipe borrowed from one coherent stored source.
///
/// The source and its original workspace remain live for the consumer callback.
pub struct RecipeSource<'source, 'memory, 'resources> {
    bytes: &'source [u8],
    capture: &'source TypedFailureCapture,
    failure: &'source RefCell<Option<JournalError>>,
    memory: &'memory ScopedMemory<'resources, precision_pass_host::PassContext>,
}

impl fmt::Debug for RecipeSource<'_, '_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecipeSource")
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

impl<'memory, 'resources> RecipeSource<'_, 'memory, 'resources> {
    pub(in crate::derived) fn with_verified(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, precision_pass_host::PassContext>,
        visit: &mut impl FnMut(
            &RecipeSource<'_, 'memory, 'resources>,
        ) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = checked_workspace_size(
            0,
            &[
                size_of::<Self>(),
                size_of::<RefCell<Option<JournalError>>>(),
                size_of::<TypedFailureCapture>(),
                size_of::<Result<ControlFlow<()>, TypedFailureBoundaryError<JournalError>>>(),
                size_of::<
                    precision_resource_bounds::MemoryReservation<
                        '_,
                        'resources,
                        precision_pass_host::PassContext,
                    >,
                >(),
                size_of::<(&[u8], &ScopedMemory<'_, precision_pass_host::PassContext>)>(),
                size_of::<&mut ()>(),
            ],
        )
        .map_err(DerivedError::from)?;
        let admission = memory.reserve(frame);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = admission.map_err(DerivedError::from)?;
        with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let source = RecipeSource {
                bytes,
                capture,
                failure: &failure,
                memory,
            };
            let consumed = visit(&source);
            match failure.into_inner() {
                Some(failure) => Err(failure),
                None => consumed,
            }
        })
        .map_err(|error| match error {
            TypedFailureBoundaryError::Operation(source) => source,
            TypedFailureBoundaryError::Unreported => {
                DerivedError::UnreportedSourceInspection.into()
            }
        })
    }
}

impl RecipeSource<'_, '_, '_> {
    /// Compares complete canonical recipe identities, including the realisation.
    ///
    /// Neither canonical record nor historical recipe is materialized.
    /// A nested source stop returns `ControlFlow::Break` without a comparison.
    ///
    /// # Errors
    /// Original workspace or canonical projection refusal.
    pub fn matches(&self, expected: &DerivedRecipe) -> Result<ControlFlow<(), bool>, JournalError> {
        self.matches_value(expected)
    }

    fn matches_value(
        &self,
        expected: &dyn WireValue,
    ) -> Result<ControlFlow<(), bool>, JournalError> {
        let context = self.memory.admission();
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = self
            .memory
            .checked_bytes(
                size_of::<HashSink>() as u64,
                size_of::<InputIdentity>() as u64,
            )
            .and_then(|bytes| {
                self.memory
                    .checked_bytes(bytes, size_of_val(&checkpoint) as u64)
            })
            .and_then(|bytes| {
                self.memory.checked_bytes(
                    bytes,
                    size_of::<
                        precision_resource_bounds::MemoryReservation<
                            '_,
                            '_,
                            precision_pass_host::PassContext,
                        >,
                    >() as u64,
                )
            });
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(DerivedError::from)?;
        let reservation = self.memory.reserve(frame);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _reservation = reservation.map_err(DerivedError::from)?;
        let ControlFlow::Continue(actual) = hash_stored_bytes(self.bytes, self.memory, |_| {
            crate::derived::checked_checkpoint(&mut checkpoint)
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut candidate = HashSink::new();
        if emit_scoped_checked(
            expected,
            EmissionMode::Record,
            &mut candidate,
            self.memory,
            &mut checkpoint,
        )
        .map_err(crate::derived::checked_emission_failure::<precision_pass_host::PassContext>)?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(actual == candidate.finish()))
    }
}

impl WireValue for RecipeSource<'_, '_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let checkpoint = || {
            self.memory
                .admission()
                .checkpoint()
                .map_err(DerivedError::from)
                .map_err(JournalError::from)
        };
        let projected = crate::derived::storage::stored_row::with_row_checked::<
            DerivedRecipe,
            _,
            Infallible,
        >(self.bytes, self.memory, &checkpoint, |_, value| {
            Ok(value.visit_root(visitor))
        });
        match projected {
            Ok(ControlFlow::Continue(Ok(()))) => ControlFlow::Continue(()),
            Ok(ControlFlow::Continue(Err(never))) => match never {},
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => {
                self.capture.retain_failure(
                    self.failure,
                    || source,
                    |source| DerivedError::from(source).into(),
                );
                ControlFlow::Break(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_project_format::{
        EmissionMode, StoredRootError, encode_identity, encode_record, open_stored_object,
    };
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use super::*;

    #[test]
    fn recipe_storage_compares_compiled_and_frozen_input_descriptors_in_both_modes() {
        let bounds = ResourceBounds::default();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(32).unwrap();
        for count in [0, 1] {
            let recipe =
                crate::derived::tests::support::stored_header_with_frozen_inputs(count).recipe;
            assert_eq!(recipe.decoder.frozen_inputs.len(), count);
            let encodings = [
                (EmissionMode::Record, encode_record(&recipe).unwrap()),
                (EmissionMode::Identity, encode_identity(&recipe).unwrap()),
            ];
            for (mode, bytes) in encodings {
                let ControlFlow::Continue(row) =
                    open_stored_object::<DerivedRecipe, _, 11>(&bytes, mode, &memory).unwrap()
                else {
                    panic!("the canonical recipe stopped")
                };
                assert_eq!(row.identity_bytes(), bytes);
                assert_eq!(memory.retained_bytes(), 32);

                let identity = String::from_utf8(encode_record(&recipe.identity).unwrap()).unwrap();
                let original = std::str::from_utf8(&bytes).unwrap();
                assert!(original.contains(&identity));
                let spaced = identity.replacen(r#""producer":{"#, r#""producer":{ "#, 1);
                assert_ne!(spaced, identity);
                let changed = original.replacen(&identity, &spaced, 1);
                let error =
                    open_stored_object::<DerivedRecipe, _, 11>(changed.as_bytes(), mode, &memory)
                        .unwrap_err();
                assert!(matches!(error, StoredRootError::NotCanonical), "{error:?}");
                assert_eq!(memory.retained_bytes(), 32);
            }
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn recipe_storage_checks_empty_and_nonempty_analysis_requests() {
        let bounds = ResourceBounds::default();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(32).unwrap();
        let mut recipe = crate::derived::tests::support::stored_header().recipe;
        recipe.request.minimum_string_characters = u32::MAX;

        for entries in [
            vec![],
            vec![precision_binary_model::VirtualAddress::new(u64::MAX)],
        ] {
            recipe.request.additional_entries = entries;
            for (mode, bytes) in [
                (EmissionMode::Record, encode_record(&recipe).unwrap()),
                (EmissionMode::Identity, encode_identity(&recipe).unwrap()),
            ] {
                let ControlFlow::Continue(row) =
                    open_stored_object::<DerivedRecipe, _, 11>(&bytes, mode, &memory).unwrap()
                else {
                    panic!("the canonical recipe stopped")
                };
                assert_eq!(row.identity_bytes(), bytes);
                assert_eq!(memory.retained_bytes(), 32);

                let original = std::str::from_utf8(&bytes).unwrap();
                let invalid = original.replacen(
                    r#""minimum_string_characters":4294967295"#,
                    r#""minimum_string_characters":4294967296"#,
                    1,
                );
                assert_ne!(invalid, original);
                let error =
                    open_stored_object::<DerivedRecipe, _, 11>(invalid.as_bytes(), mode, &memory)
                        .unwrap_err();
                assert!(matches!(error, StoredRootError::Model { .. }), "{error:?}");
                assert_eq!(memory.retained_bytes(), 32);
            }
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn recipe_storage_checks_canonical_mixed_output_scopes() {
        use precision_binary_model::ImageStage;
        use precision_claims::{FactKind, OutputScope};
        use precision_types::TypeId;
        use precision_wire_model::{CollectionSourceError, ObjectModelError};

        let bounds = ResourceBounds::default();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(32).unwrap();
        let mut recipe = crate::derived::tests::support::stored_header().recipe;
        let kinds = [FactKind::Name, FactKind::Comment].into_iter().collect();
        let address = OutputScope::Address {
            input: recipe.request.input,
            stage: ImageStage::RuntimeImage,
            kinds,
        };
        let types = OutputScope::Types {
            types: [TypeId::from_digest([1; 32]), TypeId::from_digest([2; 32])]
                .into_iter()
                .collect(),
            kinds: [FactKind::DataType].into_iter().collect(),
        };
        for scopes in [
            vec![],
            vec![address.clone()],
            vec![types.clone(), address, types],
        ] {
            recipe.scope = scopes;
            for (mode, bytes) in [
                (EmissionMode::Record, encode_record(&recipe).unwrap()),
                (EmissionMode::Identity, encode_identity(&recipe).unwrap()),
            ] {
                let ControlFlow::Continue(row) =
                    open_stored_object::<DerivedRecipe, _, 11>(&bytes, mode, &memory).unwrap()
                else {
                    panic!("the canonical recipe stopped")
                };
                assert_eq!(row.identity_bytes(), bytes);
                assert_eq!(memory.retained_bytes(), 32);
                if !recipe.scope.is_empty() {
                    let original = std::str::from_utf8(&bytes).unwrap();
                    let disordered =
                        original.replacen(r#"["name","comment"]"#, r#"["comment","name"]"#, 1);
                    assert_ne!(disordered, original);
                    let noncanonical = disordered.replacen(
                        r#""artifact":"journal-native-fixture-composition""#,
                        r#""artifact":"\u006aournal-native-fixture-composition""#,
                        1,
                    );
                    assert_ne!(noncanonical, disordered);
                    let result = open_stored_object::<DerivedRecipe, _, 11>(
                        noncanonical.as_bytes(),
                        mode,
                        &memory,
                    );
                    assert!(
                        matches!(
                            result,
                            Err(StoredRootError::Model {
                                source: ObjectModelError::Members(CollectionSourceError::Element {
                                    index: 9,
                                    ..
                                }),
                            })
                        ),
                        "{result:?}"
                    );
                    assert_eq!(memory.retained_bytes(), 32);
                }
            }
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn selected_recipe_source_compares_large_complete_metadata_without_owning_it() {
        let recipe = crate::derived::tests::support::stored_header_with_frozen_inputs(3_000).recipe;
        let bytes = encode_record(&recipe).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
        assert!(bytes.len() as u64 > bounds.limit(ResourceBound::PassMemory));
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let mut visited = false;
        let consumed = RecipeSource::with_verified(&bytes, &memory, &mut |source| {
            assert!(matches!(
                source.matches(&recipe)?,
                ControlFlow::Continue(true)
            ));
            let mut changed = recipe.clone();
            changed.decoder.frozen_inputs.pop();
            assert!(matches!(
                source.matches(&changed)?,
                ControlFlow::Continue(false)
            ));
            visited = true;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
        assert!(consumed.is_continue());
        assert!(visited);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn selected_recipe_source_preserves_the_original_live_sibling_admission() {
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let bounds = ResourceBounds::builder().pass_memory_bytes(4_096).build();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let bytes = encode_record(&recipe).unwrap();
        let consumed = RecipeSource::with_verified(&bytes, &memory, &mut |source| {
            let sibling = memory.reserve(4_096 - memory.retained_bytes()).unwrap();
            assert!(
                matches!(source.matches(&recipe), Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: 4_096, attempted,
                }
            ))) if attempted > 4_096)
            );
            assert_eq!(memory.retained_bytes(), 4_096);
            drop(sibling);
            Ok(ControlFlow::Continue(()))
        })
        .unwrap();
        assert!(consumed.is_continue());
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn explicit_recipe_projection_propagates_its_original_refusal() {
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let bytes = encode_record(&recipe).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(4_096).build();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let result = RecipeSource::with_verified(&bytes, &memory, &mut |source| {
            let sibling = memory.reserve(4_096 - memory.retained_bytes()).unwrap();
            let _ =
                precision_wire_model::project(source, &mut |_| panic!("projection after refusal"));
            assert_eq!(memory.retained_bytes(), 4_096);
            drop(sibling);
            Ok(ControlFlow::Continue(()))
        });
        assert!(
            matches!(result, Err(JournalError::Derived(DerivedError::Bound(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 4_096, attempted },
        ))) if attempted > 4_096)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn selected_recipe_comparison_preserves_a_prior_typed_stop() {
        let bounds = ResourceBounds::default();
        let context = crate::derived::tests::support::pass_context(&bounds);
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(32).unwrap();
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let bytes = encode_record(&recipe).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(
                RecipeSource::with_verified(&bytes, &memory, &mut |_| panic!(
                    "consumer after stop"
                ))
                .unwrap()
                .is_break()
            );
            assert_eq!(memory.retained_bytes(), 32);
            Err::<(), _>(std::io::Error::other("original recipe stop"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original recipe stop")
        );
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn selected_recipe_comparison_stops_inside_text_with_the_original_deadline() {
        use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText};
        use std::{cell::Cell, sync::Arc};

        #[derive(Debug)]
        struct ExpiringText<'a> {
            clock: &'a precision_clock::ManualClock,
            budget: std::time::Duration,
            attempted: &'a Cell<usize>,
        }
        impl WireCharacters for ExpiringText<'_> {
            fn utf8_len(&self) -> usize {
                3
            }
            fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                self.attempted.set(self.attempted.get() + 1);
                visitor('a')?;
                self.clock.advance(self.budget);
                self.attempted.set(self.attempted.get() + 1);
                visitor('b')?;
                self.attempted.set(self.attempted.get() + 1);
                visitor('c')
            }
        }
        impl WireValue for ExpiringText<'_> {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(WireNode::Text(WireText::Characters(self)))
            }
        }
        let bounds = ResourceBounds::default();
        let mut declarations = precision_pass_host::PassBudget::resource_declarations();
        declarations.declare(
            ResourceBound::PassTimeBudget,
            precision_resource_bounds::BoundRole::Attestation,
        );
        let owner = precision_resource_bounds::ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let clock = Arc::new(precision_clock::ManualClock::new());
        let context = precision_pass_host::PassContext::builder()
            .resources(owner.resources())
            .deadline(precision_pass_host::Deadline::starting_with(
                clock.clone(),
                bounds.pass_time_budget(),
            ))
            .build();
        let memory = ScopedMemory::new(&context);
        let sibling = memory.reserve(32).unwrap();
        let attempted = Cell::new(0);
        let text = ExpiringText {
            clock: &clock,
            budget: bounds.pass_time_budget(),
            attempted: &attempted,
        };
        let recipe = crate::derived::tests::support::stored_header().recipe;
        let bytes = encode_record(&recipe).unwrap();
        let stopped = RecipeSource::with_verified(&bytes, &memory, &mut |source| {
            source
                .matches_value(&text)
                .map(|flow| flow.map_continue(drop))
        });
        assert!(matches!(
            stopped,
            Err(JournalError::Derived(DerivedError::Graph(
                precision_pass_host::PassStop::DeadlineReached
            )))
        ));
        assert_eq!(attempted.get(), 2);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
