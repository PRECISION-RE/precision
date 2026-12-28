use precision_binary_model::VirtualAddress;
use precision_claims::{
    NativeQualificationRefusal, NativeReference, NativeReturnQuery, ReadObservation,
};
use serde::Serialize;

/// One ordinal row of a namespace, as the evidence listing returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = NamespaceEvidenceView)]
pub enum NamespaceEvidence {
    /// A read observation of the execution view.
    Read(ReadObservation),
    /// A qualified instruction reference.
    Reference(NativeReference),
    /// A return address read by the qualification.
    ReturnRead(VirtualAddress),
    /// A return query of the qualification.
    ReturnQuery(NativeReturnQuery),
    /// A qualification refusal.
    Refusal(NativeQualificationRefusal),
}

/// An evidence row lent while its original stored-model admission is live.
#[derive(Debug, Clone, Copy)]
pub enum NamespaceEvidenceRef<'row> {
    /// Read observation of the execution view.
    Read(&'row ReadObservation),
    /// Qualified instruction reference.
    Reference(&'row NativeReference),
    /// Return address read by the qualification.
    ReturnRead(&'row VirtualAddress),
    /// Return query of the qualification.
    ReturnQuery(&'row NativeReturnQuery),
    /// Qualification refusal.
    Refusal(&'row NativeQualificationRefusal),
}
