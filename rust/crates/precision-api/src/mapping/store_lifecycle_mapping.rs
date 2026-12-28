use connectrpc::{ConnectError, ErrorCode, ErrorDetail};
use precision_contract::precision::store::v1 as wire;
use precision_journal::{JournalError, StoreLayoutLift};

use crate::constants::{
    STORE_LAYOUT_REMEDY, STORE_REOPEN_EVIDENCE, STORE_REOPEN_KIND, STORE_REOPEN_REMEDY,
    STORE_UNCLASSIFIED_KIND,
};
use crate::errors::constants::STORE_LAYOUT_DETAIL_TYPE;

/// The mapping between the store lifecycle operations and their wire messages.
#[derive(Debug, Clone, Copy)]
pub struct StoreLifecycleMapping;

impl StoreLifecycleMapping {
    /// The answer for a store this build admits.
    #[must_use]
    pub fn admitted() -> wire::GetStoreAdmissionResponse {
        wire::GetStoreAdmissionResponse {
            admission: Some(wire::get_store_admission_response::Admission::Admitted(
                Box::default(),
            )),
            ..Default::default()
        }
    }

    /// The typed refusal of a store this build refuses, `None` for a failure the lift does not remedy.
    #[must_use]
    pub fn refusal(error: &JournalError) -> Option<wire::StoreLayoutRefusal> {
        Some(wire::StoreLayoutRefusal {
            kind: error.store_layout_refusal_kind()?.to_owned(),
            evidence: crate::errors::ErrorDiagnostic::Chain(error).to_string(),
            remedy: STORE_LAYOUT_REMEDY.to_owned(),
            ..Default::default()
        })
    }

    /// The refusal of a store held for a failure that is no store layout refusal, which the hold never does: the
    /// evidence is the failure and the kind says the classification is missing.
    #[must_use]
    pub fn unclassified_refusal(error: &JournalError) -> wire::StoreLayoutRefusal {
        wire::StoreLayoutRefusal {
            kind: STORE_UNCLASSIFIED_KIND.to_owned(),
            evidence: crate::errors::ErrorDiagnostic::Chain(error).to_string(),
            remedy: STORE_LAYOUT_REMEDY.to_owned(),
            ..Default::default()
        }
    }

    /// The refusal of a store whose lift commit failed: it is unusable until it is reopened.
    #[must_use]
    pub fn reopen_required() -> wire::StoreLayoutRefusal {
        wire::StoreLayoutRefusal {
            kind: STORE_REOPEN_KIND.to_owned(),
            evidence: STORE_REOPEN_EVIDENCE.to_owned(),
            remedy: STORE_REOPEN_REMEDY.to_owned(),
            ..Default::default()
        }
    }

    /// The answer for a store this build refuses.
    #[must_use]
    pub fn refused(refusal: wire::StoreLayoutRefusal) -> wire::GetStoreAdmissionResponse {
        wire::GetStoreAdmissionResponse {
            admission: Some(wire::get_store_admission_response::Admission::Refused(
                Box::new(refusal),
            )),
            ..Default::default()
        }
    }

    /// What a lift did.
    #[must_use]
    pub fn lift(lifted: &StoreLayoutLift) -> wire::LiftStoreLayoutResponse {
        wire::LiftStoreLayoutResponse {
            ordinal: lifted.ordinal,
            discarded_rows: u64::try_from(lifted.discarded.rows()).unwrap_or(u64::MAX),
            baselines_unavailable: lifted.baselines.namespaces,
            headers_without_namespace: lifted.baselines.unattributable_headers,
            ..Default::default()
        }
    }

    /// The error a request that needs an admitted store receives while the store is refused.
    ///
    /// The code is `failed_precondition`, the message names the evidence and the remedy, and the typed refusal is
    /// the error detail, so a client acts on the kind and never on the text.
    #[must_use]
    pub fn refusal_error(refusal: &wire::StoreLayoutRefusal) -> ConnectError {
        ConnectError::new(
            ErrorCode::FailedPrecondition,
            format!("{}; {}", refusal.evidence, refusal.remedy),
        )
        .with_detail(ErrorDetail::from_message(STORE_LAYOUT_DETAIL_TYPE, refusal))
    }
}
