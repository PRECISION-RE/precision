use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound};

/// Resources shared by a native request and its admitted response.
pub fn retention_declarations() -> BoundDeclarations {
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    for bound in [
        ResourceBound::ProjectRecordSize,
        ResourceBound::PassTimeBudget,
    ] {
        declarations.declare(bound, BoundRole::Attestation);
    }
    declarations
}

/// Resource roles of the actual loaded input and native producer.
pub fn producer_declarations(
    load_declarations: &BoundDeclarations,
    metadata: Option<&dyn precision_msvc::MsvcMetadata>,
) -> BoundDeclarations {
    let mut declarations = retention_declarations();
    declarations
        .extend(&precision_static_analysis::RecursiveAnalysis::resource_declarations_for(metadata));
    declarations.extend(load_declarations);
    declarations
}

#[cfg(test)]
mod tests {
    use super::retention_declarations;
    use precision_resource_bounds::{BoundDeclarations, ResourceBound};

    fn names_the_response_size(declarations: &BoundDeclarations) -> bool {
        declarations
            .iter()
            .any(|(bound, _)| bound == ResourceBound::ApiResponseSize)
    }

    #[test]
    fn no_retention_or_producer_part_declares_the_response_size_bound() {
        assert!(!names_the_response_size(&retention_declarations()));
        assert!(!names_the_response_size(
            &precision_static_analysis::RecursiveAnalysis::resource_declarations_for(None)
        ));
        assert!(!names_the_response_size(
            &precision_pass_host::PassBudget::resource_declarations()
        ));
    }
}
