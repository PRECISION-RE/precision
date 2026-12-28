use std::ops::ControlFlow;

use precision_decimal_integer::DecimalText;
use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};

#[cfg(test)]
thread_local! {
    pub(super) static ROOT_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

use crate::ResourceLimit;

impl WireValue for ResourceLimit {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        #[cfg(test)]
        ROOT_VISITS.with(|visits| visits.set(visits.get() + 1));
        visitor(WireNode::Text(WireText::Characters(self)))
    }
}

impl WireCharacters for ResourceLimit {
    fn utf8_len(&self) -> usize {
        DecimalText::new(self.value()).utf8_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        DecimalText::new(self.value()).visit_characters(visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, ResourceLimit, WireCharacters};

    #[test]
    fn resource_limit_character_views_preserve_decimal_string_spelling_and_early_stop() {
        for value in [0, 1, 9_007_199_254_740_991, 9_007_199_254_740_992, u64::MAX] {
            let limit = ResourceLimit::new(value);
            let expected = serde_json::to_value(limit).unwrap();
            let mut text = String::new();
            assert_eq!(
                limit.visit_characters(&mut |character| {
                    text.push(character);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(Some(text.as_str()), expected.as_str());
            assert_eq!(limit.utf8_len(), text.len());
            let mut visits = 0;
            assert_eq!(
                limit.visit_characters(&mut |_| {
                    visits += 1;
                    ControlFlow::Break(())
                }),
                ControlFlow::Break(())
            );
            assert_eq!(visits, 1);
        }
    }
}
