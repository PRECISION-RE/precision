use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::{FileOffset, StageAddress, StageAddressSourceError, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, NativeQualificationRefusal, NativeReference, NativeReferenceSourceError,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    BufferedModelError, ModelProjectionError, Projection, SourceModel, checked_workspace_size,
    projection_checkpoint,
};

use super::element::{decimal_workspace_bytes, read_canonical_decimal};
use super::fieldwise::stored_members;
use super::nested::{Emission, Projected, reborrow_emission};
use super::{CanonicalStoredMembers, ModelSourceError, StoredObjectModel};
use crate::codec::source::SourceFlow;
use crate::codec::{EmissionError, SourceError};

stored_members! {
    NativeReference, NativeReferenceSourceError, 6;
    0: "bytes" => project_byte_sequence => Field5,
    1: "input" => project_input_identity => Field0,
    2: "instruction" => project_decimal_address::<VirtualAddress> => Field1,
    3: "kind" => project_reference_kind => Field4,
    4: "source" => project_object::<StageAddress, 2> => Field2,
    5: "target" => project_object::<StageAddress, 2> => Field3,
}

impl StoredObjectModel<2> for StageAddress {
    const MEMBERS: [&'static str; 2] = ["address", "stage"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(
            members.is_text(0)
                && (members.has_text(1, "file_image") || members.has_text(1, "runtime_image")),
        ))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        let file = members.has_text(1, "file_image");
        match index {
            0 if file => members
                .project_decimal_address::<FileOffset>(index, emission)
                .map_err(|failure| {
                    failure.map_domain(|source| {
                        StageAddressSourceError::PayloadBuffered0(ModelProjectionError::Domain {
                            source: BufferedModelError::Domain { source },
                        })
                    })
                }),
            0 => members
                .project_decimal_address::<VirtualAddress>(index, emission)
                .map_err(|failure| {
                    failure.map_domain(|source| {
                        StageAddressSourceError::PayloadBuffered1(ModelProjectionError::Domain {
                            source: BufferedModelError::Domain { source },
                        })
                    })
                }),
            1 => {
                if let Some((_, sink)) = emission {
                    let tag: &[u8] = if file {
                        b"\"file_image\""
                    } else {
                        b"\"runtime_image\""
                    };
                    sink.accept(tag)
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(Projection::Completed))
            }
            _ => Ok(None),
        }
    }
}

#[derive(Clone, Copy)]
enum AddressRefusal {
    UnprovenRoot,
    PresentationOnly,
    NotExecutable,
}

impl AddressRefusal {
    fn select<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
    ) -> Option<Self> {
        if members.has_text(1, "unproven_root") {
            Some(Self::UnprovenRoot)
        } else if members.has_text(1, "presentation_only") {
            Some(Self::PresentationOnly)
        } else if members.has_text(1, "not_executable") {
            Some(Self::NotExecutable)
        } else {
            None
        }
    }

    const fn literal(self) -> &'static [u8] {
        match self {
            Self::UnprovenRoot => b"\"unproven_root\"",
            Self::PresentationOnly => b"\"presentation_only\"",
            Self::NotExecutable => b"\"not_executable\"",
        }
    }
}

const ADDRESS_LITERAL_SCRATCH: u64 =
    (size_of::<(&[u8], &[u8])>() + decimal_workspace_bytes()) as u64;

fn address_literal(source: &[u8]) -> Option<&[u8]> {
    let (_, rest) = read_canonical_decimal(source.strip_prefix(b"\"")?)?;
    let tail = rest.strip_prefix(b"\"")?;
    source.get(..source.len() - tail.len())
}

/// Checks the complete canonical decimal spelling of a stored virtual address.
/// Other spellings are left to the ordinary model and canonical comparison.
///
/// # Errors
/// Original resource or scoped projection refusal.
#[doc(hidden)]
pub fn is_canonical_stored_virtual_address<A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    const MAX_DIGITS: usize = u64::MAX.ilog10() as usize + 1;
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some(digits) = bytes
        .strip_prefix(b"\"")
        .and_then(|body| body.strip_suffix(b"\""))
    else {
        return Ok(ControlFlow::Continue(false));
    };
    if digits.is_empty()
        || digits.len() > MAX_DIGITS
        || digits.len() > 1 && digits.first() == Some(&b'0')
        || !digits.iter().all(u8::is_ascii_digit)
    {
        return Ok(ControlFlow::Continue(false));
    }
    let workspace = checked_workspace_size(
        ADDRESS_LITERAL_SCRATCH,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>>>(),
            size_of::<&[u8]>(),
        ],
    )
    .map_err(SourceError::from)?;
    let frame = memory.reserve(workspace);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(|source| SourceError::Admission { offset: 0, source })?;
    let canonical = address_literal(bytes).is_some_and(|spelling| spelling.len() == bytes.len());
    drop(frame);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(canonical))
}

impl<A: ResourceAdmission + ?Sized, const N: usize> CanonicalStoredMembers<'_, '_, '_, '_, A, N> {
    fn project_reference_kind(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <CrossReferenceKind as SourceModel>::Error> {
        let workspace = (size_of::<std::slice::Iter<'_, CrossReferenceKind>>()
            + size_of::<(&[u8], Option<&[u8]>)>()) as u64;
        if let Some(projected) = self.project_local_literal(
            index,
            reborrow_emission(&mut emission),
            workspace,
            |source| {
                let text = source.strip_prefix(b"\"")?;
                let tail = CrossReferenceKind::ALL.iter().find_map(|kind| {
                    text.strip_prefix(kind.name().as_bytes())?
                        .strip_prefix(b"\"")
                })?;
                source.get(..source.len() - tail.len())
            },
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<CrossReferenceKind>(index, emission)
    }

    fn project_decimal_address<Address: SourceModel>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, Address::Error> {
        if let Some(projected) = self.project_local_literal(
            index,
            reborrow_emission(&mut emission),
            ADDRESS_LITERAL_SCRATCH,
            address_literal,
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<Address>(index, emission)
    }
}

/// Proves the complete address string from the original checked source.
fn canonical_address<'source, A: ResourceAdmission + ?Sized>(
    members: &CanonicalStoredMembers<'_, 'source, '_, '_, A, 2>,
) -> SourceFlow<Option<&'source [u8]>, A::Error> {
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some(position) = members.positions.get(0) else {
        return Ok(ControlFlow::Continue(None));
    };
    let offset = position.value();
    let Some(source) = members
        .document
        .bytes
        .get(offset..)
        .filter(|source| source.first() == Some(&b'"'))
    else {
        return Ok(ControlFlow::Continue(None));
    };
    let bytes =
        const {
            checked_workspace_size(
                ADDRESS_LITERAL_SCRATCH,
                &[
                    size_of::<
                        Result<ControlFlow<(), Option<&[u8]>>, SourceError<A::Error, Infallible>>,
                    >(),
                    size_of::<MemoryReservation<'_, '_, A>>(),
                    size_of::<(&[u8], usize)>(),
                ],
            )
        }
        .map_err(SourceError::from)?;
    let frame = members.memory().reserve(bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
    let checked = address_literal(source);
    drop(frame);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(checked))
}

impl StoredObjectModel<2> for NativeQualificationRefusal {
    const MEMBERS: [&'static str; 2] = ["address", "cause"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        if AddressRefusal::select(members).is_none() {
            return Ok(ControlFlow::Continue(false));
        }
        Ok(canonical_address(members)?.map_continue(|address| address.is_some()))
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        let bytes = match index {
            0 => match canonical_address(members)
                .map_err(|source| ModelSourceError::Source { source })?
            {
                ControlFlow::Continue(address) => address,
                ControlFlow::Break(()) => return Ok(Some(Projection::Stopped)),
            },
            1 => AddressRefusal::select(members).map(AddressRefusal::literal),
            _ => return Ok(None),
        }
        .ok_or(ModelSourceError::Visitor {
            source: EmissionError::ReplayChanged,
        })?;
        if let Some((_, sink)) = emission {
            sink.accept(bytes)
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(Projection::Completed))
    }
}
