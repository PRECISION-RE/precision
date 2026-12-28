#[path = "../support/prepared_integer.rs"]
mod prepared_integer;
#[path = "../support/numeric_source.rs"]
mod source;

use std::cell::Cell;
use std::error::Error;
use std::num::{IntErrorKind, ParseIntError};
use std::ops::ControlFlow;

use precision_fixtures::SourceScratchAccount;
use precision_wire_model as wire_model;
use precision_wire_model::{
    Buffered, ModelProjectionError, Projection, ScratchRefusal, SourceConstruction, SourceContext,
    SourceModel, WireNode, construct_model_value, project, project_model_value,
};

use prepared_integer::PreparedInteger;
use source::Source;

fn assert_refused_before_effects<Model: SourceModel>() {
    let account = SourceScratchAccount::new(32);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let provider = Cell::new(0);
    let consumer = Cell::new(0);
    let result =
        project_model_value::<Model, _>(&context, &Source::new(&provider, "7"), &mut |_| {
            consumer.set(consumer.get() + 1);
            ControlFlow::Continue(())
        });
    assert!(
        matches!(result, Err(ModelProjectionError::Scratch(ScratchRefusal))),
        "unadmitted {} entrance reached work: {result:?}",
        std::any::type_name::<Model>(),
    );
    assert_eq!(provider.get(), 0);
    assert_eq!(consumer.get(), 0);
    assert_eq!(account.retained(), 32);
    assert!(matches!(account.refusal(), Some((32, requested)) if requested > 0));
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn direct_route_is_admitted_before_provider_and_consumer_effects() {
    assert_refused_before_effects::<u8>();
}

#[test]
fn staged_route_is_admitted_before_provider_and_consumer_effects() {
    assert_refused_before_effects::<PreparedInteger>();
}

#[test]
fn buffered_route_is_admitted_before_provider_and_consumer_effects() {
    assert_refused_before_effects::<Buffered<u8>>();
}

fn completed_retention<Model: SourceModel>(limit: u64, stop: bool) -> u64 {
    let account = SourceScratchAccount::new(limit);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let provider = Cell::new(0);
    let consumer = Cell::new(0);
    let during = Cell::new(0);
    let result =
        project_model_value::<Model, _>(&context, &Source::new(&provider, "7"), &mut |value| {
            consumer.set(consumer.get() + 1);
            during.set(account.retained());
            assert!(
                account.retained() >= 32 + size_of::<ModelProjectionError<Model::Error>>() as u64
            );
            project(value, &mut |node| {
                assert!(matches!(node, WireNode::Unsigned(7)));
                ControlFlow::Continue(())
            })
            .unwrap();
            if stop {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
    assert_eq!(
        result,
        if stop {
            Projection::Stopped
        } else {
            Projection::Completed
        }
    );
    assert_eq!(provider.get(), 1);
    assert_eq!(consumer.get(), 1);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
    during.get()
}

/// The smallest limit under which the route completes beside its sibling: the peak of what it holds.
fn required_limit<Model: SourceModel>() -> u64 {
    SourceScratchAccount::smallest_limit(32, |account| {
        let context = SourceContext::charged(account);
        let Ok(_sibling) = context.reserve(32, 1) else {
            return;
        };
        let provider = Cell::new(0);
        let _ =
            project_model_value::<Model, _>(&context, &Source::new(&provider, "7"), &mut |value| {
                let _ = project(value, &mut |_| ControlFlow::Continue(()));
                ControlFlow::Continue(())
            });
    })
}

/// `releases_preparation` states that the route reaches its peak while it prepares, before it asks the provider
/// for the source, so that delivery holds less than that peak.
fn assert_raised_boundary_and_unwind<Model: SourceModel>(releases_preparation: bool) {
    let required = required_limit::<Model>();
    assert!(required > 32);
    let held = completed_retention::<Model>(required, false);
    assert_eq!(completed_retention::<Model>(required, true), held);
    if releases_preparation {
        assert!(held < required);
    } else {
        assert_eq!(held, required);
    }

    let account = SourceScratchAccount::new(required - 1);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let provider = Cell::new(0);
    let result =
        project_model_value::<Model, _>(&context, &Source::new(&provider, "7"), &mut |_| {
            panic!("one-byte-below admission must precede delivery")
        });
    assert!(matches!(
        result,
        Err(ModelProjectionError::Scratch(ScratchRefusal))
    ));
    assert_eq!(provider.get(), usize::from(!releases_preparation));
    assert_eq!(account.retained(), 32);
    let (retained, requested) = account.refusal().unwrap();
    assert_eq!(retained + requested, required);
    drop(sibling);
    assert_eq!(account.retained(), 0);

    let account = SourceScratchAccount::new(4096);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        project_model_value::<Model, _>(&context, &Source::new(&provider, "7"), &mut |_| {
            assert_eq!(account.retained(), held);
            panic!("consumer unwinds while the route is admitted")
        })
    }));
    assert_eq!(
        unwind.unwrap_err().downcast_ref::<&str>(),
        Some(&"consumer unwinds while the route is admitted")
    );
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn all_routes_keep_exact_boundary_stop_and_unwind_reservations() {
    assert_raised_boundary_and_unwind::<u8>(false);
    assert_raised_boundary_and_unwind::<PreparedInteger>(true);
    assert_raised_boundary_and_unwind::<Buffered<u8>>(false);
}

fn assert_original_domain_cause<Model: SourceModel>() {
    let account = SourceScratchAccount::new(4096);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let provider = Cell::new(0);
    let result =
        project_model_value::<Model, _>(&context, &Source::new(&provider, "300"), &mut |_| {
            panic!("invalid integer must not reach its consumer")
        })
        .unwrap_err();
    let mut cause: &(dyn Error + 'static) = &result;
    loop {
        if let Some(integer) = cause.downcast_ref::<ParseIntError>() {
            assert_eq!(integer.kind(), &IntErrorKind::PosOverflow);
            break;
        }
        cause = cause
            .source()
            .expect("original numeric cause remains walkable");
    }
    assert_eq!(provider.get(), 1);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn all_routes_retain_the_original_model_refusal_through_provider_return() {
    assert_original_domain_cause::<u8>();
    assert_original_domain_cause::<PreparedInteger>();
    assert_original_domain_cause::<Buffered<u8>>();
}

fn assert_construction_route<Model: SourceConstruction<Value = u8>>() {
    let account = SourceScratchAccount::new(32);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let provider = Cell::new(0);
    let result = construct_model_value::<Model, _>(&context, &Source::new(&provider, "7"));
    assert!(matches!(
        result,
        Err(ModelProjectionError::Scratch(ScratchRefusal))
    ));
    assert_eq!(provider.get(), 0);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);

    let account = SourceScratchAccount::new(4096);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    assert_eq!(
        construct_model_value::<Model, _>(&context, &Source::new(&provider, "7")).unwrap(),
        ControlFlow::Continue(7)
    );
    assert_eq!(provider.get(), 1);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn construction_and_projection_share_original_route_admission() {
    assert_construction_route::<u8>();
    assert_construction_route::<PreparedInteger>();
    assert_construction_route::<Buffered<u8>>();
}
