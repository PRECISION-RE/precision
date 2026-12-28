use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::assessed_claim::AssessedClaim;
use super::checked_value_claims::CheckedValueClaims;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::suppressed_claims::SuppressedClaims;
use crate::{Claim, ClaimId, ConflictMember, FactKey};

/// One ordered fact group borrowed from its still-live assessed input.
pub(super) struct AssessedGroup<'group, 'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
{
    pub(super) entries: &'group [AssessedClaim<'claims>],
    pub(super) fact: FactKey,
    pub(super) memory: &'memory ScopedMemory<'resources, A>,
    pub(super) _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'group, 'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    AssessedGroup<'group, 'claims, 'memory, 'resources, A>
{
    /// Exact claims in stable identity order for this fact.
    pub(super) fn entries(&self) -> &'group [AssessedClaim<'claims>] {
        self.entries
    }

    /// The fact shared by every assessed claim in this group.
    pub(super) fn fact(&self) -> FactKey {
        self.fact
    }

    /// Computes causal suppression under this group's original account.
    pub(super) fn suppressed<E>(
        &self,
        scope: Option<ConflictMember>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<SuppressedClaims<'memory, 'resources, A>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::checked_precedence::suppressed(self.entries, scope, self.memory, checkpoint)
    }

    /// Reads a live decision's exact membership scope with the original checkpoint.
    pub(super) fn member_scope<E>(
        &self,
        identity: ClaimId,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<ConflictMember>, E> {
        checkpoint()?;
        for entry in self.entries {
            checkpoint()?;
            if entry.claim.id() == identity {
                return Ok(
                    if matches!(entry.assessment, super::assessed_claim::Assessment::Live(_)) {
                        entry
                            .claim
                            .content()
                            .decision()
                            .and_then(crate::ClaimDecision::member)
                    } else {
                        None
                    },
                );
            }
        }
        Ok(None)
    }

    /// Selects ranked values from this fact under the same admission.
    pub(super) fn value_claims<E, T>(
        &self,
        select: &mut impl FnMut(
            &'claims Claim,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<Option<&'claims T>, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<CheckedValueClaims<'claims, 'memory, 'resources, A, T>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        CheckedValueClaims::collect(self.entries, self.memory, select, checkpoint)
    }

    /// Resolves this return-behavior group under the original account.
    pub(super) fn no_return<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            crate::ReturnBehavior,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::no_return_resolver::checked_fact(self, checkpoint)
    }

    /// Resolves this switch-layout group under the original account.
    pub(super) fn switch_layout<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            crate::SwitchLayout,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::switch_resolver::checked_layout(self, checkpoint)
    }

    /// Ranks this function-body group under the original account.
    #[cfg(test)]
    pub(super) fn boundaries_contest<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<
            'claims,
            'memory,
            'resources,
            A,
            crate::FunctionBody,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::boundary_resolver::checked_contest(self, checkpoint)
    }

    /// Resolves this function-body group under the original account.
    pub(super) fn boundaries<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_function_fact::ScopedFunctionFact<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::boundary_resolver::checked_fact(self, checkpoint)
    }

    /// Resolves call-target memberships under the original account.
    pub(super) fn call_targets<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::set::ScopedSetResolution<
            'claims,
            'memory,
            'resources,
            A,
            precision_binary_model::StageAddress,
            crate::SetAssertion<precision_binary_model::StageAddress>,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::call_target_resolver::checked_call_targets(self, checkpoint)
    }

    /// Resolves switch-target memberships under the original account.
    pub(super) fn switch_targets<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::set::ScopedSetResolution<
            'claims,
            'memory,
            'resources,
            A,
            precision_binary_model::StageAddress,
            crate::SetAssertion<precision_binary_model::StageAddress>,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::switch_resolver::checked_switch_targets(self, checkpoint)
    }

    /// Resolves retained comments under the original account.
    pub(super) fn comments<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_comment_resolution::ScopedCommentResolution<'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::scoped_comment_resolution::ScopedCommentResolution::resolve(self, checkpoint)
    }

    /// Collects primary and alias names under the original account.
    #[cfg(test)]
    pub(super) fn name_claims<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_name_claims::CheckedNameClaims<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::checked_name_claims::CheckedNameClaims::collect(self, checkpoint)
    }

    /// Resolves primary and alias names under the original account.
    pub(super) fn names<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_name_resolution::ScopedNameResolution<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::scoped_name_resolution::ScopedNameResolution::resolve(self, checkpoint)
    }

    /// Resolves reference memberships under the original account.
    pub(super) fn references<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::set::ScopedSetResolution<
            'claims,
            'memory,
            'resources,
            A,
            crate::CrossReference,
            crate::ReferenceAssertion,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::reference_resolver::checked_references(self, checkpoint)
    }

    /// Resolves the original prototype contest before contextual constraints.
    pub(super) fn original_prototype<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            crate::PrototypeAssertion,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_original_prototype(self, checkpoint)
    }

    /// Ranks prototype contenders against their original type graph.
    pub(super) fn constrained_prototype<E>(
        &self,
        analysed: &[precision_binary_model::InputIdentity],
        types: &super::typing::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            crate::PrototypeAssertion,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_constrained_prototype(self, analysed, types, checkpoint)
    }

    /// Resolves prototype values and complete retained constraint evidence.
    pub(super) fn prototype<E>(
        &self,
        analysed: &[precision_binary_model::InputIdentity],
        types: &super::typing::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::typing::ScopedPrototypeResolution<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::ScopedPrototypeResolution::resolve(self, analysed, types, checkpoint)
    }

    /// Resolves data type values and complete retained constraint evidence.
    pub(super) fn data_type<E>(
        &self,
        analysed: &[precision_binary_model::InputIdentity],
        types: &super::typing::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::typing::ScopedDataTypeResolution<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::ScopedDataTypeResolution::resolve(self, analysed, types, checkpoint)
    }

    /// Ranks data type assertions under the original account and checkpoint.
    pub(super) fn data_type_contest<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<
            'claims,
            'memory,
            'resources,
            A,
            crate::DataTypeAssertion,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let claims = self.value_claims(
            &mut |claim, _| {
                Ok(match claim.content().value() {
                    crate::FactValue::DataType { assertion } => Some(assertion),
                    _ => None,
                })
            },
            checkpoint,
        )?;
        claims.contest(
            &mut |left, right, checkpoint| left.compare_checked(right, &mut || checkpoint()),
            checkpoint,
        )
    }

    /// Retains the unconstrained data type contest with its payload owners.
    pub(super) fn original_data_type_scalar<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_data_type_scalar::ScopedDataTypeScalar<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let contest = self.data_type_contest(checkpoint)?;
        super::scoped_data_type_scalar::ScopedDataTypeScalar::from_contest(contest, checkpoint)
    }

    /// Ranks data type contenders against their original effective type graph.
    pub(super) fn constrained_data_type<E>(
        &self,
        analysed: &[precision_binary_model::InputIdentity],
        types: &super::typing::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_data_type_scalar::ScopedDataTypeScalar<'claims, 'memory, 'resources, A>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_constrained_data_type(self, analysed, types, checkpoint)
    }

    /// Ranks calling convention assertions under the original account and checkpoint.
    pub(super) fn convention_contest<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<
            'claims,
            'memory,
            'resources,
            A,
            crate::ConventionAssertion,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let claims = self.value_claims(
            &mut |claim, _| {
                Ok(match claim.content().value() {
                    crate::FactValue::CallingConvention { assertion } => Some(assertion),
                    _ => None,
                })
            },
            checkpoint,
        )?;
        claims.contest(
            &mut |left, right, checkpoint| left.compare_checked(right, &mut || checkpoint()),
            checkpoint,
        )
    }

    /// Retains ranked convention supports, common storage and disagreement.
    pub(super) fn convention_selection<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_convention_selection::ScopedConventionSelection<
            'claims,
            'memory,
            'resources,
            A,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let contest = self.convention_contest(checkpoint)?;
        let scalar = super::scoped_convention_scalar::ScopedConventionScalar::from_contest(
            contest, checkpoint,
        )?;
        super::scoped_convention_selection::ScopedConventionSelection::from_scalar(
            self.fact(),
            scalar,
            self.entries(),
            checkpoint,
        )
    }

    /// Resolves the original type shape before contextual constraints.
    pub(super) fn original_type_shape<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            precision_types::TypeShape,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_original_shape(self, checkpoint)
    }

    /// Resolves the original type width before contextual constraints.
    pub(super) fn original_type_size<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            precision_binary_model::BitCount,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_original_size(self, checkpoint)
    }

    /// Ranks type widths after applying eligible numeric evidence.
    pub(super) fn constrained_type_size<E>(
        &self,
        analysed: &[precision_binary_model::InputIdentity],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::scoped_fixed_fact::ScopedFixedFact<
            'claims,
            'memory,
            'resources,
            A,
            precision_binary_model::BitCount,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::typing::checked_constrained_size(self, analysed, checkpoint)
    }
}
