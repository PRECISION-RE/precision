use precision_claims::FunctionBody;

use super::{CoffExitEvidence, CoffExtentCause, CoffReferenceEvidence, CoffTableEvidence};
use crate::CoffByteClassRange;

/// Whether a declared function extent is qualified, with its body or every cause that refuses it.
///
/// Every verdict whose walk ran carries the same evidence.
/// That evidence is the class of every byte and the dispatch tables the walk resolved.
/// Only a qualified verdict carries a body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoffExtentVerdict {
    /// The extent is proven: the body is the code its root reaches with the bytes its span declares.
    ///
    /// A sole root's body is its whole section.
    Qualified {
        /// Canonical file-image body of the declaring section's original bytes.
        body: FunctionBody,
        /// Coverage limits reported beside the body, such as unresolved indirect transfers; empty when complete.
        lower_bound: Vec<CoffExtentCause>,
        /// Class of every byte of the declaring section, in order; the runs cover the whole section.
        classes: Vec<CoffByteClassRange>,
        /// Dispatch tables that the walk resolved in the declaring section.
        tables: Vec<CoffTableEvidence>,
        /// Address references into the declaring section, each with whether a walk reaches its target.
        references: Vec<CoffReferenceEvidence>,
        /// Places where a walk leaves the declaring section.
        exits: Vec<CoffExitEvidence>,
    },
    /// The extent is not proven; every cause that refuses it is listed.
    Unqualified {
        /// Every cause, never an empty list.
        causes: Vec<CoffExtentCause>,
        /// Class of every byte of the walked section, in order; empty when no walk ran.
        classes: Vec<CoffByteClassRange>,
        /// Dispatch tables that the walk resolved; empty when no walk ran.
        tables: Vec<CoffTableEvidence>,
        /// Address references into the declaring section; empty when no walk ran.
        references: Vec<CoffReferenceEvidence>,
        /// Places where a walk leaves the declaring section; empty when no walk ran.
        exits: Vec<CoffExitEvidence>,
    },
}

impl CoffExtentVerdict {
    /// A refusal decided before any walk ran, which therefore carries no byte classes and no table evidence.
    pub(crate) fn unwalked(causes: Vec<CoffExtentCause>) -> Self {
        Self::Unqualified {
            causes,
            classes: Vec::new(),
            tables: Vec::new(),
            references: Vec::new(),
            exits: Vec::new(),
        }
    }
}
