//! Two packages of one commit publish the same namespace and the same certificate; only their realisations differ.

use crate::common::native_publication::native_fixture_of_package;

#[test]
fn two_packages_of_one_commit_share_namespace_claims_and_qualification() {
    let first = native_fixture_of_package(&[0xc3], "journal-package-first");
    let second = native_fixture_of_package(&[0xc3], "journal-package-second");
    assert_ne!(first.recipe, second.recipe);
    assert_eq!(
        first.recipe.namespace().unwrap(),
        second.recipe.namespace().unwrap()
    );
    assert_eq!(first.claims, second.claims);
    assert_eq!(first.qualification, second.qualification);
}
