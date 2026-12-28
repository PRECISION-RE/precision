mod native_fixture;

pub(crate) use native_fixture::NativeFixture;

/// Bytes of the code section a fixture has at least.
const FIXTURE_SECTION_BYTES: usize = 0x200;

/// Minimum string characters of the fixture request unless a test names another.
const FIXTURE_MINIMUM_STRING_CHARACTERS: u32 = 4;

/// Artifact of the attested providers of the fixture unless a test names its package.
const FIXTURE_ARTIFACT: &str = "journal-native-fixture-composition";

/// Analysis semantics the packages of the two-package test declare, so that the artifact stays realisation only.
const PACKAGE_SEMANTICS: &str = "journal-package-semantics";

use crate::common::person;
use precision_binary_model::{ImageStage, InputIdentity, VirtualAddress};
use precision_claims::{
    AnalysisRequest, Claim, ClaimContent, Element, EvidenceClass, FactKey, NativeReference,
    Producer, ProducerName, ProducerVersion, SourceClass,
};
use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_journal::{CacheConfiguration, CacheIdentity, DerivedRecipe};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{Deadline, PassContext};
use precision_reproducibility::{ArtifactIdentity, ProviderReproducibility};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{NativeQualification, QualificationRequest, qualify_native};
use std::collections::BTreeSet;

pub(crate) fn native_fixture(code: &[u8]) -> NativeFixture {
    native_fixture_with_returns(code, &BTreeSet::new())
}

pub(crate) fn native_fixture_with_returns(
    code: &[u8],
    known: &BTreeSet<VirtualAddress>,
) -> NativeFixture {
    native_fixture_with_resources(code, known, &ResourceBounds::default())
}

pub(crate) fn native_fixture_with_bounds(code: &[u8], bounds: &ResourceBounds) -> NativeFixture {
    native_fixture_with_resources(code, &BTreeSet::new(), bounds)
}

fn native_fixture_with_resources(
    code: &[u8],
    known: &BTreeSet<VirtualAddress>,
    bounds: &ResourceBounds,
) -> NativeFixture {
    native_fixture_with_declarations(code, known, bounds, &default_declarations())
}

/// The fixture of `code` with `minimum` string characters in its analysis request.
pub(crate) fn native_fixture_with_minimum_characters(code: &[u8], minimum: u32) -> NativeFixture {
    native_fixture_built(
        code,
        &BTreeSet::new(),
        &ResourceBounds::default(),
        &default_declarations(),
        minimum,
        default_artifact(),
        None,
    )
}

/// The fixture of `code` built by the package named `package`, whose attested providers carry that artifact.
pub(crate) fn native_fixture_of_package(code: &[u8], package: &str) -> NativeFixture {
    native_fixture_built(
        code,
        &BTreeSet::new(),
        &ResourceBounds::default(),
        &default_declarations(),
        FIXTURE_MINIMUM_STRING_CHARACTERS,
        ArtifactIdentity::new(package).unwrap(),
        Some(PACKAGE_SEMANTICS),
    )
}

fn default_artifact() -> ArtifactIdentity {
    ArtifactIdentity::new(FIXTURE_ARTIFACT).unwrap()
}

fn default_declarations() -> precision_resource_bounds::BoundDeclarations {
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(
        precision_resource_bounds::ResourceBound::PassTimeBudget,
        precision_resource_bounds::BoundRole::Attestation,
    );
    declarations
}

pub(crate) fn standalone_context(
    bounds: &ResourceBounds,
) -> (precision_resource_bounds::ResourceRunOwner, PassContext) {
    let declarations = default_declarations();
    let owner = precision_resource_bounds::ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(
            std::sync::Arc::new(precision_clock::ManualClock::new()),
            bounds.pass_time_budget(),
        ))
        .build();
    (owner, context)
}

pub(crate) fn read_scoped_certificate(
    snapshot: &precision_journal::ArbitrationSnapshot,
    selectors: &[precision_claims::ReadSelector],
    context: &PassContext,
) -> Result<precision_journal::AdmittedReadCertificate, precision_journal::JournalError> {
    match snapshot.read_certificate(selectors, context)? {
        std::ops::ControlFlow::Continue(certificate) => Ok(certificate),
        std::ops::ControlFlow::Break(()) => panic!("read certificate stopped"),
    }
}

/// Native execution that consumed every declared capacity, for the longest attestation row the registry allows.
pub(crate) fn native_fixture_with_the_longest_attestation(code: &[u8]) -> NativeFixture {
    use precision_resource_bounds::{BoundRole, ResourceBound};
    let declarations = ResourceBound::ALL
        .iter()
        .map(|bound| (*bound, BoundRole::Attestation))
        .collect();
    let fixture = native_fixture_with_declarations(
        code,
        &BTreeSet::new(),
        &ResourceBounds::default(),
        &declarations,
    );
    for bound in ResourceBound::ALL {
        fixture.run.resources().check(*bound, 0).unwrap();
    }
    fixture
}

pub(crate) fn native_fixture_with_declarations(
    code: &[u8],
    known: &BTreeSet<VirtualAddress>,
    bounds: &ResourceBounds,
    declarations: &precision_resource_bounds::BoundDeclarations,
) -> NativeFixture {
    native_fixture_built(
        code,
        known,
        bounds,
        declarations,
        FIXTURE_MINIMUM_STRING_CHARACTERS,
        default_artifact(),
        None,
    )
}

/// The image whose code section starts with `code`, the rest of it breakpoints.
///
/// Code that fits the section of the small image keeps that image exactly, since saved inputs name its identity; longer
/// code grows the section.
fn fixture_image(code: &[u8]) -> Vec<u8> {
    let mut section = code.to_vec();
    section.resize(code.len().max(FIXTURE_SECTION_BYTES), 0xcc);
    if code.len() > FIXTURE_SECTION_BYTES {
        return precision_fixtures::small_image_with_code(&section);
    }
    let mut bytes = precision_fixtures::small_image();
    let offset = precision_fixtures::SMALL_IMAGE_CODE_FILE_OFFSET;
    bytes[offset..offset + FIXTURE_SECTION_BYTES].copy_from_slice(&section);
    bytes
}

fn native_fixture_built(
    code: &[u8],
    known: &BTreeSet<VirtualAddress>,
    bounds: &ResourceBounds,
    declarations: &precision_resource_bounds::BoundDeclarations,
    minimum_string_characters: u32,
    artifact: ArtifactIdentity,
    semantics: Option<&str>,
) -> NativeFixture {
    let loader = ObjectLoader::attested_declaring(artifact.clone(), semantics).unwrap();
    let decoder = IcedDecoder::attested_declaring(artifact.clone(), semantics).unwrap();
    let bytes = fixture_image(code);
    let image = loader.load(&bytes, bounds).unwrap();
    let parent = precision_resource_bounds::ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(declarations)
        .build();
    let parent_context = PassContext::builder()
        .resources(parent.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    let (run, context) = parent_context.producer_scope(bounds, declarations).unwrap();
    let qualification = qualify_native(
        QualificationRequest::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&decoder)
            .additional_entries(&[])
            .no_return_functions(known)
            .build(),
        &context,
    )
    .unwrap();
    let producer = Producer::builder()
        .name(ProducerName::new("journal-native-fixture").unwrap())
        .version(ProducerVersion::new("1.0.0").unwrap())
        .build();
    let request = AnalysisRequest::builder()
        .input(image.identity())
        .producer(producer.clone())
        .additional_entries(Vec::new())
        .minimum_string_characters(minimum_string_characters)
        .build();
    let ProviderReproducibility::Attested(load_origin) = loader.reproducibility() else {
        panic!("fixture loader has no attestation")
    };
    let ProviderReproducibility::Attested(decoder) = decoder.reproducibility() else {
        panic!("fixture decoder has no attestation")
    };
    let recipe = DerivedRecipe::builder()
        .identity(
            CacheIdentity::builder()
                .input(image.identity())
                .producer(producer.clone())
                .configuration(CacheConfiguration::of(code))
                .build(),
        )
        .request(request)
        .stage(ImageStage::FileImage)
        .mapping(qualification.mapping())
        .load_origin(load_origin)
        .decoder(decoder)
        .artifact(artifact)
        .bounds(run.resources().identity_bounds())
        .qualification(InputIdentity::of_content(
            b"fixture-native-reference-qualification",
        ))
        .scope(vec![NativeReference::output_scope(image.identity())])
        .build();
    let claims = qualified_claims(
        &qualification,
        image.identity(),
        &producer,
        &run.resources(),
        &[],
    );
    NativeFixture::builder()
        .bytes(bytes)
        .run(run)
        .context(context)
        .recipe(recipe)
        .claims(claims)
        .qualification(qualification)
        .build()
}

fn qualified_claims(
    qualification: &NativeQualification,
    input: InputIdentity,
    producer: &Producer,
    resources: &precision_resource_bounds::ResourceRun,
    dependencies: &[FactKey],
) -> Vec<Claim> {
    qualification
        .references()
        .iter()
        .flat_map(|reference| {
            reference.values().into_iter().map(|value| {
                Claim::new(
                    ClaimContent::builder()
                        .bounds(resources)
                        .element(Element::new(input, reference.source()))
                        .value(value)
                        .source(SourceClass::BinaryDerivedProof)
                        .producer(producer.clone())
                        .attribution(person())
                        .dependencies(dependencies.to_vec())
                        .evidence(EvidenceClass::Exact)
                        .build()
                        .unwrap(),
                )
            })
        })
        .collect()
}
