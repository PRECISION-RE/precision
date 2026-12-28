use crate::{Membership, PrototypeAssertion, ReturnBehavior, SwitchLayout};

/// Scalar values whose complete comparison and copy are fixed-size operations.
pub(super) trait FixedScalar: Copy + Ord {}

impl FixedScalar for ReturnBehavior {}
impl FixedScalar for SwitchLayout {}
impl FixedScalar for Membership {}
impl FixedScalar for PrototypeAssertion {}
impl FixedScalar for precision_types::TypeShape {}
impl FixedScalar for precision_binary_model::BitCount {}
