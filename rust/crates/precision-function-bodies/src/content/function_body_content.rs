use bon::Builder;
use precision_binary_model::{BitCount, Machine, StageAddress};
use precision_claims::FunctionBody;
use precision_pass_host::PassBudget;

use super::{FunctionBodyContentIdentity, FunctionBodyContentInput, digest};
use crate::traversal::BYTE_CHUNK_SIZE;
use crate::{FunctionBodyBacking, FunctionBodyContentError, backing::normalize};

/// Complete retained body bytes and relative-layout identity, without origin or extent promotion.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct FunctionBodyContent<'body, 'data> {
    body: &'body FunctionBody,
    entry: StageAddress,
    machine: Machine,
    mode: BitCount,
    backing: Vec<FunctionBodyBacking<'data>>,
    identity: FunctionBodyContentIdentity,
}

impl<'body, 'data> FunctionBodyContent<'body, 'data> {
    /// Reach declarations for complete body-content admission and comparison.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(
            precision_resource_bounds::ResourceBound::InputSize,
            precision_resource_bounds::BoundRole::Attestation,
        );
        declarations
    }

    /// Admit every original byte against canonical geometry and compute its exact identity.
    ///
    /// # Errors
    /// Invalid entry, contradictory/incomplete backing, wrong stage or original pass refusal.
    pub fn parse(
        input: &FunctionBodyContentInput<'body, '_, 'data>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, FunctionBodyContentError> {
        budget.checkpoint()?;
        input.body.validate_entry(input.entry)?;
        let backing = normalize(input.body, input.backing, budget)?;
        let identity = digest::identity(input, &backing, budget)?;
        budget.charge::<Self>(0)?;
        Ok(Self::builder()
            .body(input.body)
            .entry(input.entry)
            .machine(input.machine)
            .mode(input.mode)
            .backing(backing)
            .identity(identity)
            .build())
    }

    /// Actual canonical geometry, retaining its original image stage and absolute positions.
    pub const fn body(&self) -> &'body FunctionBody {
        self.body
    }
    /// Actual distinguished entry in the original image stage.
    pub const fn entry(&self) -> StageAddress {
        self.entry
    }
    /// Declared processor family of the complete byte interpretation.
    pub const fn machine(&self) -> Machine {
        self.machine
    }
    /// Declared execution-mode width.
    pub const fn mode(&self) -> BitCount {
        self.mode
    }
    /// Every retained byte in sorted nonoverlapping original fragments.
    pub fn backing(&self) -> &[FunctionBodyBacking<'data>] {
        &self.backing
    }
    /// Exact relative-layout and byte-content identity.
    pub const fn identity(&self) -> FunctionBodyContentIdentity {
        self.identity
    }

    /// Compare complete relative geometry and bytes independently of absolute image placement.
    ///
    /// # Errors
    /// Original cumulative pass or cooperative deadline refusal.
    pub fn exact_eq(
        &self,
        other: &FunctionBodyContent<'_, '_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<bool, FunctionBodyContentError> {
        budget.checkpoint()?;
        if self.identity != other.identity
            || self.machine != other.machine
            || self.mode != other.mode
        {
            return Ok(false);
        }
        let left_origin = self
            .body
            .ranges()
            .next()
            .ok_or(FunctionBodyContentError::Coverage)?
            .start()
            .get();
        let right_origin = other
            .body
            .ranges()
            .next()
            .ok_or(FunctionBodyContentError::Coverage)?
            .start()
            .get();
        if self.entry.get() - left_origin != other.entry.get() - right_origin
            || self.body.ranges().len() != other.body.ranges().len()
        {
            return Ok(false);
        }
        for (left, right) in self.body.ranges().zip(other.body.ranges()) {
            budget.checkpoint()?;
            if left.length() != right.length()
                || left.start().get() - left_origin != right.start().get() - right_origin
            {
                return Ok(false);
            }
        }
        let mut left = self.backing.iter().flat_map(|piece| piece.bytes.iter());
        let mut right = other.backing.iter().flat_map(|piece| piece.bytes.iter());
        let mut position_in_chunk = 0_usize;
        loop {
            if position_in_chunk == 0 {
                budget.checkpoint()?;
            }
            match (left.next(), right.next()) {
                (None, None) => return Ok(true),
                (Some(left), Some(right)) if left == right => {}
                _ => return Ok(false),
            }
            position_in_chunk += 1;
            if position_in_chunk == BYTE_CHUNK_SIZE {
                position_in_chunk = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests;
