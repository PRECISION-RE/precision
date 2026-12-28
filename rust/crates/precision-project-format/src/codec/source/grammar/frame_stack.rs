use std::error::Error;

use precision_resource_bounds::{ResourceAdmission, ResourceBound, ResourceBoundError};

use super::container_state::ContainerState;
use crate::codec::SourceError;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};

const UPPER_SHIFT: u32 = 4;
const UPPER_PRESENT: u8 = 0x80;

#[derive(bon::Builder)]
pub(super) struct FrameStack<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    memory: &'memory ScopedMemory<'resources, A>,
    #[builder(default)]
    // Two three-bit states per byte. The high bit marks the second state.
    frames: Vec<u8>,
    charge: Option<MemoryReservation<'memory, 'resources, A>>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> FrameStack<'memory, 'resources, A> {
    pub(super) fn new(memory: &'memory ScopedMemory<'resources, A>) -> Self {
        Self::builder().memory(memory).build()
    }

    pub(super) fn len(&self) -> usize {
        self.frames.last().map_or(0, |last| {
            self.frames.len() * 2 - usize::from(last & UPPER_PRESENT == 0)
        })
    }
    pub(super) fn current(&self) -> Option<ContainerState> {
        self.frames.last().map(|&last| {
            let shift = if last & UPPER_PRESENT == 0 {
                0
            } else {
                UPPER_SHIFT
            };
            ContainerState::from_packed(last >> shift)
        })
    }

    fn replace_current(&mut self, state: ContainerState) {
        if let Some(last) = self.frames.last_mut() {
            let shift = if *last & UPPER_PRESENT == 0 {
                0
            } else {
                UPPER_SHIFT
            };
            *last = (*last & !(ContainerState::MASK << shift)) | (state.packed() << shift);
        }
    }
    pub(super) fn advance(
        &mut self,
        token: super::SourceKind,
    ) -> Option<super::token_role::TokenRole> {
        use super::SourceKind;
        use super::token_role::TokenRole;

        match self.current() {
            None => Some(TokenRole::Value),
            Some(ContainerState::ArrayFirst) => {
                if matches!(token, SourceKind::ArrayEnd) {
                    self.pop();
                    Some(TokenRole::Punctuation)
                } else {
                    self.replace_current(ContainerState::ArrayComma);
                    Some(TokenRole::Value)
                }
            }
            Some(ContainerState::ArrayValue) => {
                self.replace_current(ContainerState::ArrayComma);
                Some(TokenRole::Value)
            }
            Some(ContainerState::ArrayComma) => match token {
                SourceKind::Comma => {
                    self.replace_current(ContainerState::ArrayValue);
                    Some(TokenRole::Punctuation)
                }
                SourceKind::ArrayEnd => {
                    self.pop();
                    Some(TokenRole::Punctuation)
                }
                _ => None,
            },
            Some(ContainerState::ObjectFirst) => match token {
                SourceKind::ObjectEnd => {
                    self.pop();
                    Some(TokenRole::Punctuation)
                }
                SourceKind::String => {
                    self.replace_current(ContainerState::ObjectColon);
                    Some(TokenRole::MemberName)
                }
                _ => None,
            },
            Some(ContainerState::ObjectKey) => match token {
                SourceKind::String => {
                    self.replace_current(ContainerState::ObjectColon);
                    Some(TokenRole::MemberName)
                }
                _ => None,
            },
            Some(ContainerState::ObjectColon) => match token {
                SourceKind::Colon => {
                    self.replace_current(ContainerState::ObjectValue);
                    Some(TokenRole::Punctuation)
                }
                _ => None,
            },
            Some(ContainerState::ObjectValue) => {
                self.replace_current(ContainerState::ObjectComma);
                Some(TokenRole::Value)
            }
            Some(ContainerState::ObjectComma) => match token {
                SourceKind::Comma => {
                    self.replace_current(ContainerState::ObjectKey);
                    Some(TokenRole::Punctuation)
                }
                SourceKind::ObjectEnd => {
                    self.pop();
                    Some(TokenRole::Punctuation)
                }
                _ => None,
            },
        }
    }
    fn pop(&mut self) {
        if let Some(last) = self.frames.last_mut()
            && *last & UPPER_PRESENT != 0
        {
            *last &= ContainerState::MASK;
            return;
        }
        self.frames.pop();
    }

    pub(super) fn push<V: Error + 'static, C: Error + 'static>(
        &mut self,
        state: ContainerState,
        offset: usize,
    ) -> Result<(), SourceError<A::Error, V, C>> {
        if let Some(last) = self.frames.last_mut()
            && *last & UPPER_PRESENT == 0
        {
            *last |= UPPER_PRESENT | (state.packed() << UPPER_SHIFT);
            return Ok(());
        }
        if self.frames.len() == self.frames.capacity() {
            let previous_bytes = self.frames.capacity() as u64;
            let bytes = self
                .memory
                .checked_bytes(previous_bytes, previous_bytes.max(1))
                .map_err(|source| SourceError::Admission { offset, source })?;
            let capacity = usize::try_from(bytes).map_err(|_| SourceError::Admission {
                offset,
                source: self
                    .memory
                    .refuse(ResourceBoundError::RepresentationOverflow {
                        bound: ResourceBound::PassMemory,
                        value: bytes,
                        maximum: usize::MAX as u64,
                    }),
            })?;
            let charge = self
                .memory
                .reserve(bytes)
                .map_err(|source| SourceError::Admission { offset, source })?;
            self.frames
                .try_reserve_exact(capacity - self.frames.len())
                .map_err(|source| SourceError::Allocation {
                    offset,
                    bytes,
                    source,
                })?;
            self.charge = Some(charge);
        }
        self.frames.push(state.packed());
        Ok(())
    }
}
