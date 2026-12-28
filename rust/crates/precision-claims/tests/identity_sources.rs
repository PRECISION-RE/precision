//! Claim and conflict identifier sources: canonical identity text becomes the typed identifier.

#![forbid(unsafe_code)]

use std::{cell::Cell, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_claims::{ClaimId, ConflictId};
use precision_wire_model::{
    Projection, ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceModel,
    SourceNode, WireText, WireValue, project,
};

#[derive(Debug, Default)]
struct Account(Cell<u64>);

impl ScratchAccount for Account {
    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(element_size).ok_or(ScratchRefusal)?;
        self.0
            .set(self.0.get().checked_add(bytes).ok_or(ScratchRefusal)?);
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }
    fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
        self.0.set(self.0.get() - count * element_size);
    }
    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}

fn digest_text(digest: [u8; 32]) -> String {
    InputIdentity::from_digest(digest).to_string()
}

#[test]
fn claim_id_source_projects_the_identity_it_spells() {
    let digest = [0x2a; 32];
    let text = digest_text(digest);
    let account = Account::default();
    let mut projected_digest = None;
    let outcome = <ClaimId as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
        SourceNode::Text(WireText::Utf8(&text)),
        &mut |view: &dyn WireValue| {
            let mut bytes = Vec::new();
            let _ = project(view, &mut |node| {
                if let precision_wire_model::WireNode::Text(text) = node {
                    let _ = text.visit_characters(&mut |character| {
                        bytes.push(character);
                        ControlFlow::Continue(())
                    });
                }
                ControlFlow::Continue(())
            });
            projected_digest = Some(bytes.into_iter().collect::<String>());
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(outcome, Projection::Completed);
    assert_eq!(projected_digest.as_deref(), Some(text.as_str()));
    assert_eq!(account.0.get(), 0);
}

#[test]
fn conflict_id_source_refuses_a_spelling_that_is_not_an_identity() {
    let account = Account::default();
    let outcome = <ConflictId as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
        SourceNode::Text(WireText::Utf8("not-an-identity")),
        &mut |_| ControlFlow::Continue(()),
    );
    assert!(matches!(
        outcome,
        Err(precision_binary_model::InputIdentitySourceError::Parse(_))
    ));
    assert_eq!(account.0.get(), 0);
}

#[test]
fn identifier_sources_refuse_a_non_text_source() {
    let account = Account::default();
    assert!(matches!(
        <ClaimId as SourceModel>::with_source(
            &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
            SourceNode::Boolean(true),
            &mut |_| { ControlFlow::Continue(()) }
        ),
        Err(precision_binary_model::InputIdentitySourceError::Shape(_))
    ));
    assert!(matches!(
        <ConflictId as SourceModel>::with_source(
            &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
            SourceNode::Boolean(true),
            &mut |_| { ControlFlow::Continue(()) }
        ),
        Err(precision_binary_model::InputIdentitySourceError::Shape(_))
    ));
    assert_eq!(account.0.get(), 0);
}

#[test]
fn evidence_and_realisation_digests_accept_their_identity_spelling() {
    let text = digest_text([0x3c; 32]);
    let mut count = 0;
    let account = Account::default();
    let outcome = <precision_claims::EvidenceDigest as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
        SourceNode::Text(WireText::Utf8(&text)),
        &mut |_| {
            count += 1;
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(outcome, Projection::Completed);
    assert_eq!(count, 1);
    assert!(matches!(
        <precision_claims::RealisationDigest as SourceModel>::with_source(
            &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
            SourceNode::Text(WireText::Utf8("not-a-digest")),
            &mut |_| ControlFlow::Continue(()),
        ),
        Err(precision_binary_model::InputIdentitySourceError::Parse(_))
    ));
    assert_eq!(account.0.get(), 0);
}
