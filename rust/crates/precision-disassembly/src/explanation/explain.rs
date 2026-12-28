use super::encoding::Encoding;
use super::explanation_class::ExplanationClass;
use super::refusal_rules::explain_refusal;
use super::spelling_rules::explain_spelling;
use crate::comparison::DecoderVerdict;

/// The class of the explanation of a difference between two verdicts over `bytes`, `None` when no rule applies.
///
/// The rules do not depend on which decoder gave which verdict: they look at the bytes and at the shape of the pair.
pub(crate) fn explain(
    bytes: &[u8],
    primary: &DecoderVerdict,
    secondary: &DecoderVerdict,
) -> Option<ExplanationClass> {
    let encoding = Encoding::of(bytes);
    match (primary, secondary) {
        (
            DecoderVerdict::Decoded {
                length,
                mnemonic: first,
            },
            DecoderVerdict::Decoded {
                length: other_length,
                mnemonic: second,
            },
        ) if length == other_length => explain_spelling(&encoding, first.as_str(), second.as_str()),
        (DecoderVerdict::Decoded { .. }, DecoderVerdict::Failed(_))
        | (DecoderVerdict::Failed(_), DecoderVerdict::Decoded { .. }) => explain_refusal(&encoding),
        _ => None,
    }
}
