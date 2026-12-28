use std::ops::ControlFlow;

use super::{CharacterVisitor, WireCharacters};

impl WireCharacters for str {
    fn utf8_len(&self) -> usize {
        self.len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        for character in self.chars() {
            visitor(character)?;
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, WireCharacters};

    #[test]
    fn utf8_character_visits_preserve_complete_text_and_immediate_stop() {
        for text in ["", "ASCII", "é\n𐐀"] {
            assert_eq!(text.utf8_len(), text.len());
            for _ in 0..2 {
                let mut collected = String::new();
                assert_eq!(
                    text.visit_characters(&mut |character| {
                        collected.push(character);
                        ControlFlow::Continue(())
                    }),
                    ControlFlow::Continue(())
                );
                assert_eq!(collected, text);
            }
            let mut visits = 0;
            let stopped = text.visit_characters(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            });
            assert_eq!(visits, usize::from(!text.is_empty()));
            assert_eq!(
                stopped,
                if text.is_empty() {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            );
        }
    }
}
