use precision_claims::{Claim, FactKey};
use precision_journal::DerivedRecipe;
use precision_resource_bounds::ResourceRunOwner;
use precision_static_analysis::NativeQualification;

#[derive(bon::Builder)]
pub(crate) struct NativeFixture {
    pub(crate) bytes: Vec<u8>,
    pub(crate) run: ResourceRunOwner,
    pub(crate) context: precision_pass_host::PassContext,
    pub(crate) recipe: DerivedRecipe,
    pub(crate) claims: Vec<Claim>,
    pub(crate) qualification: NativeQualification,
}

impl NativeFixture {
    /// The same execution with every claim derived from `dependencies`.
    pub(crate) fn derived_from(self, dependencies: &[FactKey]) -> Self {
        let claims = super::qualified_claims(
            &self.qualification,
            self.recipe.request.input,
            &self.recipe.request.producer,
            &self.run.resources(),
            dependencies,
        );
        Self { claims, ..self }
    }

    pub(crate) fn certificate(
        &self,
        snapshot: &precision_journal::ArbitrationSnapshot,
        selectors: &[precision_claims::ReadSelector],
    ) -> Result<precision_journal::AdmittedReadCertificate, precision_journal::JournalError> {
        super::read_scoped_certificate(snapshot, selectors, &self.context)
    }
}
