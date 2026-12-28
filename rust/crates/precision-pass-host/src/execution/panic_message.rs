use std::any::Any;

use super::constants::NON_TEXT_PANIC_MESSAGE;

/// The text a panic carried, or a fixed message when its payload is not text.
pub(super) fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| NON_TEXT_PANIC_MESSAGE.to_owned())
}
