//! Actual transparent decimal count declarations.

use std::ops::ControlFlow;

use precision_binary_model::{BitCount, ByteCount, ElementCount};
use precision_wire_model::{WireNode, WireText, WireValue, project};

#[test]
fn count_declarations_preserve_decimal_strings_and_original_character_borrows() {
    for value in [0, 1, 9_007_199_254_740_992, u64::MAX] {
        let bits = BitCount::new(value);
        let bytes = ByteCount::new(value);
        let elements = ElementCount::new(value);
        let expected = value.to_string();
        for encoded in [
            serde_json::to_value(bits).unwrap(),
            serde_json::to_value(bytes).unwrap(),
            serde_json::to_value(elements).unwrap(),
        ] {
            assert_eq!(encoded.as_str(), Some(expected.as_str()));
        }
        for count in [&bits as &dyn WireValue, &bytes, &elements] {
            let projected = project(count, &mut |node| {
                let WireNode::Text(WireText::Characters(characters)) = node else {
                    panic!("count is a decimal character string")
                };
                assert!(std::ptr::addr_eq(characters, count));
                assert_eq!(characters.utf8_len(), expected.len());
                for _ in 0..2 {
                    let mut text = String::new();
                    assert_eq!(
                        characters.visit_characters(&mut |character| {
                            text.push(character);
                            ControlFlow::Continue(())
                        }),
                        ControlFlow::Continue(())
                    );
                    assert_eq!(text, expected);
                }
                let mut visits = 0;
                assert_eq!(
                    characters.visit_characters(&mut |_| {
                        visits += 1;
                        ControlFlow::Break(())
                    }),
                    ControlFlow::Break(())
                );
                assert_eq!(visits, 1);
                ControlFlow::Continue(())
            });
            assert!(matches!(
                projected,
                Ok(precision_wire_model::Projection::Completed)
            ));
        }
    }
}
