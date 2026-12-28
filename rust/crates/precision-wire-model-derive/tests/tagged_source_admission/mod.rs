mod input;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_fixtures::{RequestScratchAccount, ResumeCallback, SourceScratchAccount};
use precision_wire_model::{
    BufferedSourceError, BufferedSourceModel, ModelProjectionError, ModelVisitor, Projection,
    ProjectionError, ScratchRefusal, SourceContext, SourceModel, acquire_source, stage_source,
    try_project,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use input::Input;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = TaggedView)]
#[wire_source(error = TaggedError, buffered_error = BufferedTaggedError)]
enum Tagged {
    Ready,
    Data { value: bool },
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "tag", content = "payload")]
#[wire(view = ScopedAdjacentView)]
#[wire_source(error = ScopedAdjacentError, buffered_error = BufferedScopedAdjacentError)]
#[expect(dead_code, reason = "declared for the models its derive generates")]
enum ScopedAdjacent {
    Ready,
    Data(bool),
}

#[test]
fn adjacent_tag_keeps_the_indexed_local_refusal() {
    use precision_wire_model::{
        CollectionSourceError, ModelOperation, ObjectModelError, ReleaseToken, ScratchAccount,
        SourceScratchReceipt, SourceValue,
    };

    #[derive(Debug, Default)]
    struct FailsOnMemberScope {
        offers: Cell<usize>,
        local_offers: Cell<usize>,
        live: Cell<u64>,
    }

    impl ScratchAccount for FailsOnMemberScope {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(
            &self,
            count: u64,
            element_size: u64,
        ) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.offers.set(self.offers.get() + 1);
            self.live.set(self.live.get() + count * element_size);
            Ok(SourceScratchReceipt::raw())
        }

        fn with_local_scratch(&self, _: u64, _: &mut dyn FnMut()) -> Result<(), ScratchRefusal> {
            self.local_offers.set(self.local_offers.get() + 1);
            Err(ScratchRefusal)
        }

        fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
            self.live.set(self.live.get() - count * element_size);
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    let account = FailsOnMemberScope::default();
    let context = SourceContext::charged(&account);
    let input = Input::builder().positional(false).build();
    let mut result = None;
    let _enclosing = try_project(&true, &mut |_| {
        assert!(
            input
                .visit_source_root(&mut |source| {
                    result = Some(__ScopedAdjacentErrorTagModel::with_source(
                        &ModelOperation::raw(&context),
                        source,
                        &mut |_| panic!("a refused member scope cannot deliver a tag"),
                    ));
                    ControlFlow::Break(())
                })
                .is_break()
        );
        Ok::<_, std::convert::Infallible>(ControlFlow::Break(()))
    });
    assert!(
        matches!(
            result,
            Some(Err(ObjectModelError::Members(
                CollectionSourceError::Producer(ProjectionError::Scratch(ScratchRefusal))
            ))),
        ),
        "{result:?}"
    );
    assert_eq!(account.offers.get(), 1);
    assert_eq!(account.local_offers.get(), 1);
    assert_eq!(account.live.get(), 0);
    assert_eq!(input.effects(), (0, 0, 0));
}

fn staged(
    context: &SourceContext<'_>,
    input: &Input,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<TaggedError>> {
    let mut outcome = None;
    let checked = stage_source(input, &mut |source| {
        outcome = Some(Tagged::with_staged_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            visitor,
        ));
        ControlFlow::Continue(())
    });
    assert!(
        matches!(
            checked,
            Ok(_) | Err(ProjectionError::Scratch(ScratchRefusal))
        ),
        "{checked:?}"
    );
    outcome.unwrap()
}

fn acquired(
    context: &SourceContext<'_>,
    input: &Input,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, BufferedTaggedError> {
    let mut outcome = None;
    let checked = acquire_source(input, &mut |source| {
        outcome = Some(Tagged::with_buffered_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            visitor,
        ));
        ControlFlow::Continue(())
    });
    assert!(
        matches!(
            checked,
            Ok(_) | Err(BufferedSourceError::Scratch(ScratchRefusal))
        ),
        "{checked:?}"
    );
    outcome.unwrap()
}

fn assert_original_refusal<Domain: Error + 'static>(
    positional: bool,
    execute: impl FnOnce(
        &SourceContext<'_>,
        &Input,
        &mut ModelVisitor<'_>,
    ) -> Result<Projection, Domain>,
) {
    let account = SourceScratchAccount::new(32);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let input = Input::builder().positional(positional).build();
    let effects = Cell::new(0);
    let outcome = execute(&context, &input, &mut |_| {
        effects.set(effects.get() + 1);
        ControlFlow::Continue(())
    });
    let failure = outcome.expect_err("generated tagged executor must admit before source effects");
    let mut cause: &(dyn Error + 'static) = &failure;
    while !cause.is::<ScratchRefusal>() {
        cause = cause
            .source()
            .expect("original neutral workspace refusal remains walkable");
    }
    assert_eq!(input.effects(), (0, 0, 0));
    assert_eq!(effects.get(), 0);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn generated_staged_object_refuses_before_provider_effects() {
    assert_original_refusal(false, staged);
}

#[test]
fn generated_staged_sequence_refuses_before_provider_effects() {
    assert_original_refusal(true, staged);
}

#[test]
fn generated_acquired_object_refuses_before_provider_effects() {
    assert_original_refusal(false, acquired);
}

#[test]
fn generated_acquired_sequence_refuses_before_provider_effects() {
    assert_original_refusal(true, acquired);
}

fn assert_supported_contract<Domain: Error + 'static>(
    execute: impl Fn(&SourceContext<'_>, &Input, &mut ModelVisitor<'_>) -> Result<Projection, Domain>,
) {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let expected = serde_json::to_value(Tagged::Ready).unwrap();
    for positional in [false, true] {
        let input = Input::builder().positional(positional).build();
        for flow in [ControlFlow::Continue(()), ControlFlow::Break(())] {
            let projected = execute(&context, &input, &mut |value| {
                assert_eq!(precision_fixtures::finite_json(value), expected);
                flow
            })
            .unwrap();
            assert_eq!(projected, Projection::from(flow));
            assert_eq!(account.retained(), 32);
        }
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let _ = execute(&context, &input, &mut |_| panic!("tagged consumer unwind"));
        }));
        assert_eq!(
            panic.unwrap_err().downcast_ref::<&str>(),
            Some(&"tagged consumer unwind")
        );
        assert_eq!(account.retained(), 32);
        assert_eq!(
            execute(&context, &input, &mut |_| ControlFlow::Continue(())).unwrap(),
            Projection::Completed
        );
    }
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn generated_contracts_keep_output_stop_unwind_and_fresh_reuse() {
    assert_supported_contract(staged);
    assert_supported_contract(acquired);
}

fn assert_pending_stop<Domain: Error + 'static>(
    mut execute: impl FnMut() -> Result<Projection, Domain>,
) {
    let mut resume = || assert_eq!(execute().unwrap(), Projection::Stopped);
    let callback = RefCell::new(&mut resume as &mut dyn FnMut());
    let original = try_project(&ResumeCallback(&callback), &mut |_| {
        Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::WouldBlock))
    });
    assert!(matches!(
        original,
        Err(precision_wire_model::ProjectionVisitError::Visitor { source })
            if source.kind() == std::io::ErrorKind::WouldBlock
    ));
}

#[test]
fn generated_staged_executor_keeps_pending_stop_before_frame_admission() {
    for positional in [false, true] {
        let account = SourceScratchAccount::new(32);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let input = Input::builder().positional(positional).build();
        let prepared = stage_source(&input, &mut |source| {
            assert_pending_stop(|| {
                Tagged::with_staged_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("pending caller stop must prevent model delivery"),
                )
            });
            ControlFlow::Continue(())
        });
        assert_eq!(prepared.unwrap(), Projection::Completed);
        assert_eq!(input.effects(), (0, 0, 0));
        assert_eq!(account.refusal(), None);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}

#[test]
fn generated_acquired_executor_keeps_pending_stop_before_frame_admission() {
    for positional in [false, true] {
        let account = SourceScratchAccount::new(32);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let input = Input::builder().positional(positional).build();
        let prepared = acquire_source(&input, &mut |source| {
            assert_pending_stop(|| {
                Tagged::with_buffered_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("pending caller stop must prevent model delivery"),
                )
            });
            ControlFlow::Continue(())
        });
        assert_eq!(prepared.unwrap(), Projection::Completed);
        assert_eq!(input.effects(), (0, 0, 0));
        assert_eq!(account.refusal(), None);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}

fn assert_generated_reservation_failures<Domain: Error + 'static>(
    execute: impl Fn(&SourceContext<'_>, &Input, &mut ModelVisitor<'_>) -> Result<Projection, Domain>,
) {
    for (positional, payload) in [(false, false), (true, false), (false, true), (true, true)] {
        let account = RequestScratchAccount::builder()
            .account(SourceScratchAccount::new(u64::MAX))
            .build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let input = Input::builder()
            .positional(positional)
            .payload(payload)
            .build();
        let effects = Cell::new(0);
        assert_eq!(
            execute(&context, &input, &mut |_| {
                effects.set(effects.get() + 1);
                ControlFlow::Continue(())
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects.get(), 1);
        assert_eq!(account.retained(), 32);
        let requests = account.requests();
        assert!(requests > 2, "generated traversal admits nested execution");
        drop(sibling);
        assert_eq!(account.retained(), 0);
        for refused_request in 2..=requests {
            let account = RequestScratchAccount::builder()
                .account(SourceScratchAccount::new(u64::MAX))
                .refused_request(refused_request)
                .build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let input = Input::builder()
                .positional(positional)
                .payload(payload)
                .build();
            let effects = Cell::new(0);
            let failure = execute(&context, &input, &mut |_| {
                effects.set(effects.get() + 1);
                ControlFlow::Continue(())
            })
            .expect_err("each refused original reservation stops model delivery");
            let mut cause: &(dyn Error + 'static) = &failure;
            while !cause.is::<ScratchRefusal>() {
                cause = cause.source().unwrap_or_else(|| {
                    panic!(
                        "request {refused_request}, positional={positional}, payload={payload}: {failure:?}"
                    )
                });
            }
            assert!(account.refused());
            assert_eq!(effects.get(), 0, "request {refused_request}");
            assert_eq!(account.retained(), 32, "request {refused_request}");
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }
}

#[test]
fn every_generated_staged_reservation_keeps_the_original_refusal_and_sibling() {
    assert_generated_reservation_failures(staged);
}

#[test]
fn every_generated_acquired_reservation_keeps_the_original_refusal_and_sibling() {
    assert_generated_reservation_failures(acquired);
}
