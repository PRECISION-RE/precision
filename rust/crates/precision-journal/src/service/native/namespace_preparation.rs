use super::NativePreparationError;
use super::prepared_namespace::PreparedNamespace;
use crate::{ArbitrationSnapshot, DerivedRecipe};
use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::{ImageStage, StageAddress};
use precision_claims::{
    Claim, ClaimContent, Element, FactKey, FactKind, ReadSelector, ScopedResolvedFacts,
};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ScopedMemory;
use precision_static_analysis::{NativeQualification, NativeReturnQuery, StaticAnalysis};

/// What the reads of a native namespace are resolved against.
#[derive(Clone, Copy)]
pub(crate) struct NamespaceSources<'source> {
    pub(crate) snapshot: &'source ArbitrationSnapshot,
    pub(crate) image: &'source precision_loader::LoadedImage,
    pub(crate) report: &'source StaticAnalysis,
}

pub(crate) fn prepare_namespace(
    qualification: NativeQualification,
    recipe: &DerivedRecipe,
    NamespaceSources {
        snapshot,
        image,
        report,
    }: NamespaceSources<'_>,
    facts: &ScopedResolvedFacts<'_, '_, '_, PassContext>,
    memory: &ScopedMemory<'_, PassContext>,
    budget: &mut PassBudget<'_>,
) -> Result<std::ops::ControlFlow<(), PreparedNamespace>, PassStop> {
    let context = budget.context();
    let selector_memory = precision_resource_bounds::ScopedMemory::new(context);
    let selector_frame = selector_memory
        .reserve(size_of::<ReadSelector>() as u64)
        .map_err(PassStop::from)?;
    let mut selectors = super::ReadSelectors::new(&selector_memory, budget)?;
    selectors.insert(
        ReadSelector::Enumeration {
            input: Some(recipe.request.input),
            stage: Some(ImageStage::FileImage),
            kind: FactKind::NoReturn,
        },
        budget,
    )?;
    for query in qualification.return_queries() {
        selectors.insert(query.selector().clone(), budget)?;
    }
    for address in &report.function_property_reads {
        let selector = match image
            .mapping()
            .runtime_address_to_file_offset_checked(*address, || budget.checkpoint())?
        {
            Some(offset) => ReadSelector::Fact {
                fact: FactKey::builder()
                    .element(Element::new(
                        recipe.request.input,
                        StageAddress::FileImage(offset),
                    ))
                    .kind(FactKind::NoReturn)
                    .build(),
            },
            None => ReadSelector::Unmapped {
                input: recipe.request.input,
                address: *address,
                mapping: recipe.mapping,
                kind: FactKind::NoReturn,
            },
        };
        selectors.insert(selector, budget)?;
    }
    let reads = match snapshot.read_certificate_using(selectors.as_slice(), memory, Some(facts)) {
        Ok(std::ops::ControlFlow::Continue(reads)) => reads,
        Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
        Err(crate::JournalError::Derived(crate::DerivedError::Graph(cause))) => return Err(cause),
        Err(crate::JournalError::Derived(crate::DerivedError::Bound(cause))) => {
            return Err(cause.into());
        }
        Err(cause) => return Err(PassStop::failed(cause)),
    };
    drop(selectors);
    drop(selector_frame);
    let attribution = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new(recipe.request.producer.name().as_str())
            .map_err(NativePreparationError::from)
            .map_err(PassStop::failed)?,
    ));
    let mut claims = Vec::new();
    for reference in qualification.references() {
        for value in reference.values() {
            // Native claims carry no dependency list: the namespace certificate holds the reads.
            let claim_content = ClaimContent::builder()
                .bounds(context.resources())
                .element(Element::new(reference.input(), reference.source()))
                .value(value)
                .source(precision_claims::NativeReference::SOURCE)
                .producer(recipe.request.producer.clone())
                .attribution(attribution.clone())
                .evidence(precision_claims::NativeReference::EVIDENCE)
                .build()
                .map_err(NativePreparationError::from)
                .map_err(PassStop::failed)?;
            let claim = Claim::new(claim_content);
            let encoded = precision_project_format::encode_identity(&claim)
                .map_err(NativePreparationError::from)
                .map_err(PassStop::failed)?;
            budget.charge::<Claim>(encoded.len())?;
            claims.push(claim);
        }
    }
    charge_qualification(&qualification, budget)?;
    budget.checkpoint()?;
    Ok(std::ops::ControlFlow::Continue(
        PreparedNamespace::builder()
            .claims(claims)
            .reads(reads)
            .qualification(qualification)
            .build(),
    ))
}

fn charge_qualification(
    qualification: &NativeQualification,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    budget.charge::<NativeQualification>(0)?;
    for reference in qualification.references() {
        budget.charge::<precision_claims::NativeReference>(reference.bytes().len())?;
    }
    for _ in qualification.return_reads() {
        budget.charge::<precision_binary_model::VirtualAddress>(0)?;
    }
    for _ in qualification.return_queries() {
        budget.charge::<NativeReturnQuery>(0)?;
    }
    for refused in qualification.refusals() {
        let encoded = precision_project_format::encode_identity(refused)
            .map_err(NativePreparationError::from)
            .map_err(PassStop::failed)?;
        budget.charge::<precision_static_analysis::NativeQualificationRefusal>(encoded.len())?;
    }
    budget.checkpoint()?;
    Ok(())
}
