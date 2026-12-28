//! The identity of a pass: its name and its origin.

use precision_pass_host::{PassIdentity, PassOrigin};

use crate::common::{built_in, extension};

#[test]
fn an_identity_keeps_its_origin_and_its_name() {
    let identity = PassIdentity::builder()
        .origin(PassOrigin::Extension)
        .name("vendor-pass")
        .build()
        .unwrap();

    assert_eq!(identity.origin(), PassOrigin::Extension);
    assert_eq!(identity.name(), "vendor-pass");
}

#[test]
fn two_origins_with_one_name_are_two_identities() {
    assert_ne!(built_in("same"), extension("same"));
}

#[test]
fn an_identity_is_displayed_with_its_origin_and_name() {
    assert_eq!(built_in("sweep").to_string(), "built-in pass sweep");
    assert_eq!(extension("sweep").to_string(), "extension pass sweep");
}

#[test]
fn an_empty_name_is_refused() {
    assert!(PassIdentity::built_in("").is_err());
}

#[test]
fn a_name_with_a_control_character_is_refused() {
    assert!(PassIdentity::built_in("two\nlines").is_err());
}

#[test]
fn a_name_over_the_limit_is_refused() {
    assert!(PassIdentity::built_in(&"a".repeat(129)).is_err());
    assert!(PassIdentity::built_in(&"a".repeat(128)).is_ok());
}
