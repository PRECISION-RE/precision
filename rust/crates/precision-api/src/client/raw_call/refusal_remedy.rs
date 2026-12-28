use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use buffa::Message;
use connectrpc::ErrorDetail;
use precision_contract::precision::operation::v1::RefusalRemedy;
use precision_contract::precision::store::v1::StoreLayoutRefusal;

use crate::errors::constants::{REMEDY_DETAIL_TYPE, STORE_LAYOUT_DETAIL_TYPE};

/// The remedy the details of a refusal carry, `None` when none does or when it cannot be read.
pub(super) fn refusal_remedy(details: &[ErrorDetail]) -> Option<String> {
    let remedy = details
        .iter()
        .find_map(|detail| match detail.type_url.as_str() {
            REMEDY_DETAIL_TYPE => decoded::<RefusalRemedy>(detail).map(|detail| detail.remedy),
            STORE_LAYOUT_DETAIL_TYPE => {
                decoded::<StoreLayoutRefusal>(detail).map(|detail| detail.remedy)
            }
            _ => None,
        })?;
    Some(remedy).filter(|remedy| !remedy.is_empty())
}

/// The message a detail carries, `None` when its value cannot be read.
fn decoded<M: Message>(detail: &ErrorDetail) -> Option<M> {
    let value = detail.value.as_deref()?;
    // The protocol writes unpadded base64 and accepts both forms.
    let bytes = STANDARD_NO_PAD
        .decode(value)
        .or_else(|_| STANDARD.decode(value))
        .ok()?;
    M::decode_from_slice(&bytes).ok()
}
