//! Cumulative native retention shared by report and qualified namespace preparation.

use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::small_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::PassIdentity;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_static_analysis::{
    NativeQualificationError, QualificationRequest, RecursiveAnalysis, qualify_native_with_budget,
};
use precision_static_analysis::{
    StaticAnalysis, admit_retained_report_with_budget, charge_retained_report,
};
use std::collections::BTreeSet;

fn report() -> StaticAnalysis {
    StaticAnalysis::builder()
        .functions(Vec::new())
        .references(Vec::new())
        .diagnostics(Vec::new())
        .build()
}

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

#[test]
fn namespace_storage_cannot_reset_the_memory_charged_by_a_retained_report() {
    let bounds = ResourceBounds::default();
    let pass_context = context(bounds);
    let report = report();
    let mut admitted = admit_retained_report_with_budget(&report, &[], &pass_context).unwrap();
    let whole_limit = usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap();
    assert!(matches!(
        PassBudget::new(&pass_context).check_payload(whole_limit),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    let fresh = context(bounds);
    assert!(PassBudget::new(&fresh).check_payload(whole_limit).is_ok());
    assert!(matches!(
        admitted.charge_payload(whole_limit),
        Err(PassStop::Bound(_))
    ));
}

#[test]
fn namespace_entries_continue_the_report_entry_cardinality() {
    let pass_context = context(ResourceBounds::builder().entry_count(1).build());
    let report = report();
    let mut admitted = admit_retained_report_with_budget(&report, &[], &pass_context).unwrap();
    assert!(matches!(
        admitted.charge::<precision_claims::ReadObservation>(0),
        Err(PassStop::Bound(_))
    ));
    assert!(matches!(
        PassBudget::new(&pass_context).charge::<precision_claims::ReadObservation>(0),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2
        }))
    ));
    let fresh = context(ResourceBounds::builder().entry_count(1).build());
    assert!(
        PassBudget::new(&fresh)
            .charge::<precision_claims::ReadObservation>(0)
            .is_ok()
    );
}

#[test]
fn a_second_retained_report_cannot_reset_entry_cardinality() {
    let pass_context = context(ResourceBounds::builder().entry_count(1).build());
    let report = report();
    let mut budget = PassBudget::new(&pass_context);
    charge_retained_report(&report, &[], &mut budget).unwrap();
    assert!(matches!(
        charge_retained_report(&report, &[], &mut budget),
        Err(PassStop::Bound(_))
    ));
    assert!(matches!(
        charge_retained_report(&report, &[], &mut PassBudget::new(&pass_context)),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2
        }))
    ));
    let fresh = context(ResourceBounds::builder().entry_count(1).build());
    assert!(charge_retained_report(&report, &[], &mut PassBudget::new(&fresh)).is_ok());
}

#[test]
fn report_admission_preserves_memory_spent_before_the_report() {
    let bounds = ResourceBounds::default();
    let pass_context = context(bounds);
    let mut budget = PassBudget::new(&pass_context);
    let whole_limit = usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap();
    budget.charge_payload(whole_limit).unwrap();
    let report = report();
    assert!(matches!(
        charge_retained_report(&report, &[], &mut budget),
        Err(PassStop::Bound(_))
    ));
    assert!(matches!(
        charge_retained_report(&report, &[], &mut PassBudget::new(&pass_context)),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    let fresh = context(bounds);
    assert!(charge_retained_report(&report, &[], &mut PassBudget::new(&fresh)).is_ok());
}

#[test]
fn recursive_discovery_preserves_memory_spent_before_execution() {
    let bytes = small_image();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    let analysis_context = || {
        precision_fixtures::checked_pass_context(
            &bounds,
            RecursiveAnalysis::resource_declarations_for(None),
        )
    };
    let pass_context = analysis_context();
    let analysis = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("shared-budget-test").unwrap())
        .decoder(&IcedDecoder)
        .image(&image)
        .bytes(&bytes)
        .build();
    let mut budget = PassBudget::new(&pass_context);
    budget
        .charge_payload(usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap())
        .unwrap();
    assert!(matches!(
        analysis.run_with_budget(&mut budget),
        Err(PassStop::Bound(_))
    ));
    assert!(matches!(
        analysis.run_with_budget(&mut PassBudget::new(&pass_context)),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        }))
    ));
    let fresh = analysis_context();
    assert!(
        analysis
            .run_with_budget(&mut PassBudget::new(&fresh))
            .is_ok()
    );
}

#[test]
fn native_qualification_preserves_memory_spent_before_execution() {
    let bytes = small_image();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    let pass_context = context(bounds);
    let no_return = BTreeSet::new();
    let request = || {
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .additional_entries(&[])
            .no_return_functions(&no_return)
            .build()
    };
    let mut budget = PassBudget::new(&pass_context);
    budget
        .charge_payload(usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap())
        .unwrap();
    assert!(matches!(
        qualify_native_with_budget(request(), &mut budget),
        Err(NativeQualificationError::Pass(PassStop::Bound(_)))
    ));
    assert!(matches!(
        qualify_native_with_budget(request(), &mut PassBudget::new(&pass_context)),
        Err(NativeQualificationError::Pass(PassStop::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }
        )))
    ));
    let fresh = context(bounds);
    assert!(qualify_native_with_budget(request(), &mut PassBudget::new(&fresh)).is_ok());
}
