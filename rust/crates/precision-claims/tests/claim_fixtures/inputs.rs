use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::Element;

/// Input being analysed by the claim fixtures.
pub(crate) fn current_input() -> InputIdentity {
    InputIdentity::of_content(b"the analysed image")
}

/// A distinct build of the fixture program.
pub(crate) fn other_input() -> InputIdentity {
    InputIdentity::of_content(b"another build")
}

/// Runtime-image element of the analysed input.
pub(crate) fn element(address: u64) -> Element {
    element_of(current_input(), address)
}

/// Runtime-image element of the specified input.
pub(crate) fn element_of(input: InputIdentity, address: u64) -> Element {
    Element::new(
        input,
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}
