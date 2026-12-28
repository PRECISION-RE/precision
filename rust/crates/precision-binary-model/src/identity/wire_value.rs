use std::ops::ControlFlow;

use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};

use super::InputIdentity;
use super::constants::SHA256_HEX_CHARS;

impl WireValue for InputIdentity {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(WireText::Characters(self)))
    }
}

impl WireCharacters for InputIdentity {
    fn utf8_len(&self) -> usize {
        SHA256_HEX_CHARS
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        self.with_hexadecimal_text(|text| text.visit_characters(visitor))
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, InputIdentity, WireCharacters};

    #[test]
    fn digest_character_view_replays_exact_serde_text_and_stops_immediately() {
        let identity = InputIdentity::of_content(b"abc");
        let expected = serde_json::to_value(identity).unwrap();
        for _ in 0..2 {
            let mut text = String::new();
            assert_eq!(
                identity.visit_characters(&mut |character| {
                    text.push(character);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(Some(text.as_str()), expected.as_str());
            assert_eq!(text.len(), identity.utf8_len());
        }
        let mut visits = 0;
        assert_eq!(
            identity.visit_characters(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!(visits, 1);
    }
}
