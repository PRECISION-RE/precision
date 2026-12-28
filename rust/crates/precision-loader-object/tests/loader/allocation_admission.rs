//! Small aliased PE tables admitted before owned name and collection allocation.

use precision_loader::{ImportKind, LoadError, Loader};
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Deadline, PassContext, PassStop};
use precision_reproducibility::{ArtifactIdentity, ProviderReproducibility};
use precision_resource_bounds::{
    BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunOwner,
};

use crate::support::{Blob, ImageBuilder, READ_ONLY_DATA, SectionSpec};

#[test]
fn section_prefixes_are_admitted_before_owned_lossy_text() {
    for (field, limit, expected) in [
        (&b"\0ignored"[..], 0, ""),
        (&b".text\0xx"[..], 5, ".text"),
        (&b"\xff\xff\0xxxxx"[..], 6, "\u{fffd}\u{fffd}"),
        (&b"12345678"[..], 8, "12345678"),
    ] {
        let mut bytes = ImageBuilder::new()
            .section(SectionSpec {
                name: "",
                rva: 0x1000,
                virtual_size: 0x1000,
                characteristics: READ_ONLY_DATA,
                data: Vec::new(),
            })
            .build();
        bytes[0x178..0x180].copy_from_slice(field);
        for loader in [
            &ObjectLoader as &dyn Loader,
            &ObjectLoader::attested(ArtifactIdentity::new("complete-section-test-loader").unwrap())
                .unwrap(),
        ] {
            let bounds = ResourceBounds::builder()
                .declared_structure_size_bytes(limit)
                .build();
            let image = loader.load(&bytes, &bounds).unwrap();
            assert_eq!(image.sections()[0].name().as_str(), expected);
            if limit != 0 {
                let error = loader
                    .load(
                        &bytes,
                        &ResourceBounds::builder()
                            .declared_structure_size_bytes(limit - 1)
                            .build(),
                    )
                    .unwrap_err();
                assert!(matches!(
                    error,
                    LoadError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::DeclaredStructureSize,
                        ..
                    })
                ));
            }
            assert!(loader.load(&bytes, &ResourceBounds::default()).is_ok());
        }
    }
}

fn aliased_imports(name: &[u8], repetitions: usize) -> Vec<u8> {
    let mut imports = Blob::new();
    imports
        .dword(0, 0x2080)
        .dword(12, 0x2040)
        .dword(16, 0x2080)
        .text(64, "module.dll");
    for index in 0..repetitions {
        imports.dword(128 + index * 4, 0x2400);
    }
    imports
        .dword(128 + repetitions * 4, 0)
        .word(1024, 7)
        .bytes_at(1026, name)
        .bytes_at(1026 + name.len(), &[0]);
    let data = imports.into_bytes();
    ImageBuilder::new()
        .section(SectionSpec {
            name: ".idata",
            rva: 0x2000,
            virtual_size: u32::try_from(data.len()).unwrap(),
            characteristics: READ_ONLY_DATA,
            data,
        })
        .directory(1, 0x2000, 40)
        .build()
}

#[test]
fn repeated_backed_names_are_refused_under_a_small_cumulative_memory_budget() {
    let bytes = aliased_imports(&vec![b'x'; 4096], 8);
    let bounds = ResourceBounds::builder().pass_memory_bytes(8192).build();
    for loader in [
        &ObjectLoader as &dyn Loader,
        &ObjectLoader::attested(ArtifactIdentity::new("complete-test-loader-composition").unwrap())
            .unwrap(),
    ] {
        let origin = loader.reproducibility();
        let error = loader.load(&bytes, &bounds).unwrap_err();
        let LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 8192,
            attempted,
        }) = &error
        else {
            panic!("memory admission required: {error:?}");
        };
        assert!(*attempted > 8192);
        assert!(
            std::error::Error::source(&error)
                .unwrap()
                .downcast_ref::<ResourceBoundError>()
                .is_some()
        );
        let image = loader
            .load(
                &bytes,
                &ResourceBounds::builder().pass_memory_bytes(131_072).build(),
            )
            .unwrap();
        assert_eq!(image.imports()[0].symbols().len(), 8);
        for symbol in image.imports()[0].symbols() {
            assert!(
                matches!(symbol.kind(), ImportKind::ByName { hint: 7, name } if name == &"x".repeat(4096))
            );
        }
        assert_eq!(loader.reproducibility(), origin);
    }
}

#[test]
fn individual_name_and_lossy_output_lengths_obey_exact_configured_limits() {
    for (name, expected) in [
        (vec![b'x'; 64], "x".repeat(64)),
        (vec![0xff; 64], "\u{fffd}".repeat(64)),
    ] {
        let bytes = aliased_imports(&name, 2);
        let length = u64::try_from(expected.len()).unwrap();
        let bounds = ResourceBounds::builder()
            .declared_structure_size_bytes(length)
            .build();
        let image = ObjectLoader.load(&bytes, &bounds).unwrap();
        assert!(
            matches!(image.imports()[0].symbols()[0].kind(), ImportKind::ByName { name, .. } if name == &expected)
        );
        let error = ObjectLoader
            .load(
                &bytes,
                &ResourceBounds::builder()
                    .declared_structure_size_bytes(length - 1)
                    .build(),
            )
            .unwrap_err();
        assert!(matches!(
            error,
            LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::DeclaredStructureSize,
                ..
            })
        ));
    }
}

#[test]
fn the_attested_loader_preserves_the_actual_expired_host_deadline() {
    let loader =
        ObjectLoader::attested(ArtifactIdentity::new("complete-test-loader-composition").unwrap())
            .unwrap();
    assert!(matches!(
        loader.reproducibility(),
        ProviderReproducibility::Attested(_)
    ));
    let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
    let mut declarations = loader.resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    let error = loader
        .load_in_context(&aliased_imports(b"symbol", 2), &context)
        .unwrap_err();
    assert!(matches!(
        error,
        LoadError::Context(PassStop::DeadlineReached)
    ));
    assert!(
        std::error::Error::source(&error)
            .unwrap()
            .downcast_ref::<PassStop>()
            .is_some()
    );
    assert!(
        loader
            .load(&aliased_imports(b"symbol", 2), &ResourceBounds::default())
            .is_ok()
    );
}

#[test]
fn aliased_export_names_and_cross_directory_output_share_the_memory_budget() {
    let mut exports = Blob::new();
    exports
        .dword(12, 0x2100)
        .dword(16, 1)
        .dword(20, 8)
        .dword(24, 8)
        .dword(28, 0x2040)
        .dword(32, 0x2080)
        .dword(36, 0x20c0)
        .text(256, "exports.dll");
    for index in 0..8 {
        exports
            .dword(64 + index * 4, 0x1000)
            .dword(128 + index * 4, 0x2140)
            .word(192 + index * 2, u16::try_from(index).unwrap());
    }
    exports.text(320, &"e".repeat(1024));
    let data = exports.into_bytes();
    let directory_size = u32::try_from(data.len()).unwrap();
    let builder = ImageBuilder::new()
        .section(SectionSpec {
            name: ".edata",
            rva: 0x2000,
            virtual_size: directory_size,
            characteristics: READ_ONLY_DATA,
            data,
        })
        .directory(0, 0x2000, directory_size);
    let bytes = builder.build();
    let malformed = builder.directory(0, 0x2000, 0x800).build();
    assert!(matches!(
        ObjectLoader.load(&malformed, &ResourceBounds::default()),
        Err(LoadError::Malformed { .. })
    ));
    let error = ObjectLoader
        .load(
            &bytes,
            &ResourceBounds::builder().pass_memory_bytes(4096).build(),
        )
        .unwrap_err();
    assert!(matches!(
        error,
        LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        })
    ));
    let image = ObjectLoader
        .load(
            &bytes,
            &ResourceBounds::builder().pass_memory_bytes(65_536).build(),
        )
        .unwrap();
    let exports = image.exports().unwrap();
    assert_eq!(exports.symbols().len(), 8);
    assert!(
        exports
            .symbols()
            .iter()
            .all(|export| export.name() == Some("e".repeat(1024).as_str()))
    );
    let sample = crate::support::sample_image(crate::support::SampleOptions::default());
    assert!(
        ObjectLoader
            .load(&sample, &ResourceBounds::default())
            .is_ok()
    );
    let refused = ObjectLoader
        .load(
            &sample,
            &ResourceBounds::builder().pass_memory_bytes(2048).build(),
        )
        .unwrap_err();
    assert!(matches!(
        refused,
        LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        })
    ));
}

#[test]
fn the_copy_of_implicit_section_headers_is_admitted_before_allocation() {
    let bytes = crate::support::sample_image(crate::support::SampleOptions {
        implicit_directory_lengths: true,
        ..crate::support::SampleOptions::default()
    });
    let required = 4 * size_of::<object::pe::ImageSectionHeader>() as u64;
    let budget = ResourceBounds::builder()
        .pass_memory_bytes(required - 1)
        .build();
    assert!(matches!(
        ObjectLoader.load(&bytes, &budget),
        Err(LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            attempted,
            ..
        })) if attempted == required
    ));
    let count = ResourceBounds::builder()
        .entry_count(3)
        .pass_memory_bytes(0)
        .build();
    assert!(matches!(
        ObjectLoader.load(&bytes, &count),
        Err(LoadError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            attempted: 4,
            ..
        }))
    ));
}
