use super::constants::MAX_UTF16_UNITS;
use crate::codec::EmissionError;
use precision_wire_model::{SourceContext, WireText, try_visit_characters, try_visit_text_in};
use std::cmp::Ordering;
use std::ops::ControlFlow;

/// Compares member names by canonical UTF-16 code-unit order.
pub(super) fn compare_names(
    left: WireText<'_>,
    right: WireText<'_>,
    context: Option<&SourceContext<'_>>,
    checkpoint: &mut dyn FnMut() -> ControlFlow<()>,
) -> Result<Ordering, EmissionError> {
    if let (WireText::Utf8(left), WireText::Utf8(right)) = (left, right) {
        let mut left = left.encode_utf16();
        let mut right = right.encode_utf16();
        loop {
            if checkpoint().is_break() {
                return Err(EmissionError::Stopped);
            }
            match (left.next(), right.next()) {
                (None, None) => return Ok(Ordering::Equal),
                (None, Some(_)) => return Ok(Ordering::Less),
                (Some(_), None) => return Ok(Ordering::Greater),
                (Some(left), Some(right)) => match left.cmp(&right) {
                    Ordering::Equal => {}
                    ordering => return Ok(ordering),
                },
            }
        }
    }
    let mut position = 0_usize;
    loop {
        match (
            unit_at(left, position, context, checkpoint)?,
            unit_at(right, position, context, checkpoint)?,
        ) {
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(left_unit), Some(right_unit)) => match left_unit.cmp(&right_unit) {
                Ordering::Equal => position += 1,
                ordering => return Ok(ordering),
            },
        }
    }
}

/// Reacquires one UTF-16 code unit with a local checked search stop.
fn unit_at(
    text: WireText<'_>,
    position: usize,
    context: Option<&SourceContext<'_>>,
    checkpoint: &mut dyn FnMut() -> ControlFlow<()>,
) -> Result<Option<u16>, EmissionError> {
    if checkpoint().is_break() {
        return Err(EmissionError::Stopped);
    }
    match text {
        WireText::Utf8(value) => {
            for (index, unit) in value.encode_utf16().enumerate() {
                if checkpoint().is_break() {
                    return Err(EmissionError::Stopped);
                }
                if index == position {
                    return Ok(Some(unit));
                }
            }
            Ok(None)
        }
        WireText::Characters(characters) => {
            let mut seen = 0_usize;
            let mut found = None;
            let mut consume = |character: char| {
                if checkpoint().is_break() {
                    return Err(EmissionError::Stopped);
                }
                let mut units = [0_u16; MAX_UTF16_UNITS];
                for unit in character.encode_utf16(&mut units).iter() {
                    if seen == position {
                        found = Some(*unit);
                        return Ok::<_, EmissionError>(ControlFlow::Break(()));
                    }
                    seen += 1;
                }
                Ok(ControlFlow::Continue(()))
            };
            let projected = match context {
                Some(context) => {
                    try_visit_text_in(context, WireText::Characters(characters), &mut consume)
                }
                None => try_visit_characters(characters, &mut consume),
            }
            .map_err(|error| match error {
                precision_wire_model::ProjectionVisitError::Projection { source } => {
                    EmissionError::Projection(source)
                }
                precision_wire_model::ProjectionVisitError::Visitor { source } => source,
            })?;
            if precision_wire_model::projection_checkpoint()
                .map_err(EmissionError::Projection)?
                .is_break()
            {
                return Err(EmissionError::Stopped);
            }
            match projected {
                precision_wire_model::Projection::Completed => Ok(found),
                precision_wire_model::Projection::Stopped if found.is_some() => Ok(found),
                precision_wire_model::Projection::Stopped => Err(EmissionError::Stopped),
            }
        }
    }
}
