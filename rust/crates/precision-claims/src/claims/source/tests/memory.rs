use std::ops::ControlFlow;

use precision_wire_model::{
    ModelProjectionError, Projection, ScratchGrant, SourceContext, SourceFieldVisitError,
    SourceModel, SourceNode, SourceShape, SourceShapeError,
};

use crate::Element;

use super::super::content_facts::ContentFacts;
use super::super::error::{ContentProjectionError, FieldValueError};
use super::super::field::read_field;
use crate::test_support::ScratchLedger;

type ElementFieldFailure =
    SourceFieldVisitError<FieldValueError<ModelProjectionError<<Element as SourceModel>::Error>>>;

#[test]
fn field_result_and_protocol_slots_are_admitted_before_source_access() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(32, 1).unwrap();
    let failure = read_field::<Element>(&context, SourceNode::Null, "element", 0).unwrap_err();
    assert_null_field_shape(failure);
    let bytes = std::mem::size_of::<Option<Element>>()
        + std::mem::size_of::<Result<Projection, ElementFieldFailure>>()
        + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(
        ledger.reserved(bytes as u64),
        "field slots require {bytes} bytes"
    );
    assert_eq!(ledger.retained(), 32);
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn semantic_facts_are_admitted_before_the_first_field_and_release_on_refusal() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(32, 1).unwrap();
    let Err(failure) = ContentFacts::with_read::<false, (), ContentProjectionError>(
        &context,
        SourceNode::Null,
        None,
        |_| panic!("invalid facts cannot reach semantic validation"),
    ) else {
        panic!("null cannot supply the required semantic fields")
    };
    assert_null_field_shape(failure);
    let bytes = size_of::<ContentFacts>() as u64;
    assert!(ledger.reservation(1).is_some_and(|first| first >= bytes));
    assert_eq!(ledger.retained(), 32);
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn prior_typed_stop_precedes_fact_admission_and_field_shape_checks() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(32, 1).unwrap();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            ContentFacts::with_read::<false, (), ContentProjectionError>(
                &context,
                SourceNode::Null,
                None,
                |_| panic!("stopped facts cannot be delivered"),
            ),
            Ok(ControlFlow::Break(()))
        ));
        assert_eq!(ledger.retained(), 32);
        Err::<(), _>(std::io::Error::other("original facts stop"))
    });
    let Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) = outcome else {
        panic!("original facts stop was not returned")
    };
    assert_eq!(error.to_string(), "original facts stop");
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn proved_name_checks_the_original_empty_dependencies_before_admitting_entries() {
    use precision_wire_model::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt,
    };
    use std::cell::Cell;

    #[derive(Debug)]
    struct NameAccount {
        stop_at: usize,
        checks: Cell<usize>,
        admitted: Cell<bool>,
    }

    impl ScratchAccount for NameAccount {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            panic!("the shared caller owns the Name workspace");
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("the shared caller owns the Name workspace");
        }

        fn checkpoint(&self) -> ControlFlow<()> {
            let next = self.checks.get() + 1;
            self.checks.set(next);
            if next == self.stop_at {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            assert_eq!(count, 0);
            assert_eq!(self.checks.get(), 5);
            assert!(!self.admitted.replace(true));
            Ok(())
        }
    }

    let declaration = crate::StoredClaimDeclaration {
        element: Element::Type {
            type_id: precision_types::TypeId::from_digest([7; 32]),
        },
        anchor: None,
        class: crate::SourceClass::DebugInformation,
        evidence: crate::EvidenceClass::Exact,
        attribution: None,
        detail_present: false,
        dependencies_empty: true,
        decision_present: false,
        name_role: Some(crate::NameRole::Alias),
    };
    for stop_at in 0..=5 {
        let account = NameAccount {
            stop_at,
            checks: Cell::new(0),
            admitted: Cell::new(false),
        };
        let context = SourceContext::charged(&account);
        let result =
            super::super::content::read_stored_name_identity_inputs(&context, &declaration, true)
                .unwrap();
        assert_eq!(result.is_continue(), stop_at == 0);
        assert_eq!(account.admitted.get(), stop_at == 0);
        assert_eq!(account.checks.get(), if stop_at == 0 { 5 } else { stop_at });
    }
    let separate = NameAccount {
        stop_at: 1,
        checks: Cell::new(0),
        admitted: Cell::new(false),
    };
    let context = SourceContext::charged(&separate);
    let stopped =
        super::super::content::read_stored_name_identity_inputs(&context, &declaration, false)
            .unwrap();
    assert!(stopped.is_break());
    assert_eq!(separate.checks.get(), 1);
    assert!(!separate.admitted.get());
}

fn assert_null_field_shape(mut failure: ContentProjectionError) {
    assert!(matches!(
        failure.visit_diagnostics(&mut |_| panic!("raw field failure has no managed custody")),
        Ok(ControlFlow::Continue(()))
    ));
    let ContentProjectionError::PreparedField { field, source, .. } = failure else {
        panic!("the original typed field shape refusal must survive")
    };
    assert_eq!(field, "element");
    let cause = std::error::Error::source(&source)
        .unwrap()
        .downcast_ref::<ElementFieldFailure>()
        .unwrap();
    assert!(
        matches!(cause, SourceFieldVisitError::Shape(SourceShapeError::MismatchChoices {
        expected, found: SourceShape::Null,
    }) if *expected == [SourceShape::Object, SourceShape::Sequence])
    );
}
