use connectrpc::{ConnectError, ErrorDetail};
use precision_contract::precision::operation::v1::RefusalRemedy;

use super::constants::REMEDY_DETAIL_TYPE;

/// `error` carrying `remedy`, a sentence of the product, in a detail that a client reads apart from the message.
pub(crate) fn with_remedy(error: ConnectError, remedy: &'static str) -> ConnectError {
    with_remedies(error, &[remedy])
}

/// Keep the outcome of an edit and the action on its file together, without quoting the file name.
pub(super) fn with_remedies(error: ConnectError, remedies: &[&'static str]) -> ConnectError {
    error.with_detail(ErrorDetail::from_message(
        REMEDY_DETAIL_TYPE,
        &RefusalRemedy {
            remedy: remedies.join(" "),
            ..RefusalRemedy::default()
        },
    ))
}

#[cfg(test)]
mod tests {
    use precision_contract_projection::DescriptorModel;

    use crate::errors::constants::{REMEDY_DETAIL_TYPE, STORE_LAYOUT_DETAIL_TYPE};

    #[test]
    fn each_message_a_refusal_carries_declares_itself_a_detail() {
        let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
        for detail in [STORE_LAYOUT_DETAIL_TYPE, REMEDY_DETAIL_TYPE] {
            let message = model.message(detail).unwrap();
            assert!(model.is_refusal_detail(message).unwrap(), "{detail}");
        }
    }
}
