//! SEH4 scope tables of the objects that the locally installed MSVC 14.50 x86 compiler emitted.
//! The source is `cpp/fixtures/windows/seh/seh_scopes.c`, built with `/GS` and without it.
//!
//! Ignored by default.
//! `GENERATED_WINDOWS_CORPUS_ROOT` names `.artifacts/windows-corpus`.
//! Its `generated` directory holds the objects and the recorded command lines beside them.

#[path = "support/pass_context.rs"]
mod pass_context;
use pass_context::context;
use std::path::PathBuf;

use precision_binary_model::InputIdentity;
use precision_coff::CoffMaterial;
use precision_coff_function_extents::{
    CoffByteClass, CoffExtentCause, CoffExtentVerdict, CoffObjectOrigin, qualify_function_extents,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE;
use precision_pass_host::PassBudget;

/// Directory of the generated objects under the generated root.
const GENERATED_DIRECTORY: &str = "seh4-14.50.35717-x86";
/// Each object with the SHA-256 digest that its build recorded beside it.
const OBJECTS: [(&str, &str); 2] = [
    (
        "seh_scopes_gs.obj",
        "699f703ade4ccde1c4650f084fddbd56d78313e4e4c2ed56df3dc2f9fad87671",
    ),
    (
        "seh_scopes_nogs.obj",
        "61860f6e6502af5fb2d6c5235d5a855e0dd104a04d2b15e1bd1b10a81c31801b",
    ),
];
/// Hexadecimal radix of a digest.
const HEX_RADIX: u32 = 16;
/// Hexadecimal digits of one digest byte.
const HEX_PAIR: usize = 2;

/// The identity of a pinned digest, from its hexadecimal form.
fn pinned(hex: &str) -> Result<InputIdentity, Box<dyn std::error::Error>> {
    let mut digest = [0; 32];
    for (index, slot) in digest.iter_mut().enumerate() {
        let pair = hex
            .get(index * HEX_PAIR..(index + 1) * HEX_PAIR)
            .ok_or("a digest of 64 hexadecimal digits")?;
        *slot = u8::from_str_radix(pair, HEX_RADIX)?;
    }
    Ok(InputIdentity::from_digest(digest))
}

/// The generated object of the given name, read and checked against its pinned digest.
fn generated_object(name: &str, digest: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let root = std::env::var_os(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE)
        .ok_or("GENERATED_WINDOWS_CORPUS_ROOT names the generated corpus")?;
    let path = PathBuf::from(root)
        .join("generated")
        .join(GENERATED_DIRECTORY)
        .join(name);
    let bytes = std::fs::read(path)?;
    assert_eq!(
        InputIdentity::of_content(&bytes),
        pinned(digest)?,
        "{name} is the object that its build recorded"
    );
    Ok(bytes)
}

#[test]
#[ignore = "requires the generated SEH4 objects"]
fn generated_seh4_scope_tables_decode_into_typed_exception_entries()
-> Result<(), Box<dyn std::error::Error>> {
    for (name, digest) in OBJECTS {
        let bytes = generated_object(name, digest)?;
        let ctx = context();
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget)?;
        let mut budget = PassBudget::new(&ctx);
        let output = qualify_function_extents(
            &material,
            &IcedDecoder,
            &CoffObjectOrigin::Standalone,
            &mut budget,
        )?;

        let mut exception_bytes = 0;
        for extent in &output.extents {
            let (classes, causes) = match &extent.verdict {
                CoffExtentVerdict::Qualified {
                    classes,
                    lower_bound,
                    ..
                } => (classes, lower_bound),
                CoffExtentVerdict::Unqualified {
                    classes, causes, ..
                } => (classes, causes),
            };
            let untyped: Vec<&CoffExtentCause> = causes
                .iter()
                .filter(|cause| {
                    matches!(
                        cause,
                        CoffExtentCause::UndecodedScopeTable { .. }
                            | CoffExtentCause::UnverifiedExceptionEntry { .. }
                            | CoffExtentCause::ExceptionEntryDisagreement { .. }
                    )
                })
                .collect();
            assert!(
                untyped.is_empty(),
                "{name} section {} entry {}: the SEH4 table decodes: {untyped:?}",
                extent.witness.section.0,
                extent.entry.get()
            );
            exception_bytes += classes
                .iter()
                .filter(|run| run.class == CoffByteClass::ExceptionEntry)
                .map(|run| run.length)
                .sum::<u64>();
        }
        assert!(
            exception_bytes > 0,
            "{name}: the filter and handler of the scopes are exception entries"
        );
    }
    Ok(())
}
