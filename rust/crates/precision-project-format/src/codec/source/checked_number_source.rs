use std::fmt;
use std::ops::ControlFlow;

use precision_wire_model::SourceNumber;

pub(super) struct CheckedNumberSource<'source, 'checkpoint> {
    pub(super) number: justjson::CheckedNumber<'source>,
    pub(super) offset: usize,
    pub(super) checkpoint: &'checkpoint dyn Fn() -> ControlFlow<()>,
}

impl fmt::Debug for CheckedNumberSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CheckedNumberSource")
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

impl SourceNumber for CheckedNumberSource<'_, '_> {
    fn offset(&self) -> usize {
        self.offset
    }

    fn visit_bytes(&self, visitor: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()> {
        self.number
            .visit_bytes(
                &mut || super::checked_replay::checkpoint_result(self.checkpoint),
                &mut |byte| visitor(byte),
            )
            .unwrap_or(ControlFlow::Break(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn checkpoint_stop_precedes_the_next_borrowed_byte() {
        let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(b"12345");
        let (_, justjson::CheckedToken::Number(number)) = tokenizer
            .next_checked_with_span(&mut || Ok::<(), ()>(()))
            .unwrap()
            .unwrap()
        else {
            panic!("expected number");
        };
        let calls = Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let source = CheckedNumberSource {
            number,
            offset: 17,
            checkpoint: &checkpoint,
        };
        let mut bytes = Vec::new();
        assert!(
            source
                .visit_bytes(&mut |byte| {
                    bytes.push(byte);
                    ControlFlow::Continue(())
                })
                .is_break()
        );
        assert_eq!(source.offset(), 17);
        assert_eq!(bytes, b"12");
    }
}
