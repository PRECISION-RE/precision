use std::{marker::PhantomData, ops::ControlFlow};

use precision_wire_model::{
    Projection, ScratchGrant, SourceConstruction, SourceContext, SourceModel, SourceNode,
    projection_checkpoint,
};

use super::super::{error::ContentProjectionError, field::visit_models};
use crate::claims::identity_elements::IdentityElements;

/// Scoped fixed-value replay for one validated typed identity sequence.
#[derive(Debug)]
pub(super) struct SourceIdentityElements<'source, 'account, Value> {
    context: SourceContext<'account>,
    source: SourceNode<'source>,
    field: &'static str,
    count: u64,
    _value: PhantomData<Value>,
    _memory: ScratchGrant<'account>,
}

impl<'source, 'account, Value> SourceIdentityElements<'source, 'account, Value>
where
    Value: Copy + SourceConstruction<Value = Value>,
    <Value as SourceModel>::Error: Send + Sync,
{
    pub(super) fn new(
        context: &SourceContext<'account>,
        source: SourceNode<'source>,
        field: &'static str,
    ) -> Result<ControlFlow<(), Self>, ContentProjectionError> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = context.reserve(1, std::mem::size_of::<Self>() as u64)?;
        let ControlFlow::Continue(count) =
            walk::<Value>(context, source, field, None, &mut |_| {})?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self {
            context: *context,
            source,
            field,
            count,
            _value: PhantomData,
            _memory: memory,
        }))
    }
}

impl<Value> IdentityElements for SourceIdentityElements<'_, '_, Value>
where
    Value: Copy + SourceConstruction<Value = Value>,
    <Value as SourceModel>::Error: Send + Sync,
{
    type Element = Value;
    type Error = ContentProjectionError;
    type Stop = ();

    fn element_count(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
        Ok(projection_checkpoint()
            .map_err(|source| ContentProjectionError::FieldProjection {
                field: self.field,
                source,
            })?
            .map_continue(|()| self.count))
    }

    fn visit_elements(
        self,
        visitor: &mut dyn FnMut(Value),
    ) -> Result<ControlFlow<()>, Self::Error> {
        Ok(walk::<Value>(
            &self.context,
            self.source,
            self.field,
            Some(self.count),
            visitor,
        )?
        .map_continue(|_| ()))
    }
}

fn walk<Value>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    declared: Option<u64>,
    visitor: &mut dyn FnMut(Value),
) -> Result<ControlFlow<(), u64>, ContentProjectionError>
where
    Value: Copy + SourceConstruction<Value = Value>,
    <Value as SourceModel>::Error: Send + Sync,
{
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<u64>()
            + std::mem::size_of::<Result<Projection, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let mut count = 0_u64;
    let projected = visit_models::<Value>(context, source, field, &mut |value| {
        count = count
            .checked_add(1)
            .ok_or(ContentProjectionError::CountOverflow {
                field,
                previous: count,
            })?;
        if let Some(declared) = declared
            && count > declared
        {
            return Err(ContentProjectionError::CountExceeded {
                field,
                declared,
                observed: count,
            });
        }
        visitor(value);
        Ok(ControlFlow::Continue(()))
    })?;
    if projected == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(declared) = declared
        && count != declared
    {
        return Err(ContentProjectionError::CountMismatch {
            field,
            declared,
            actual: count,
        });
    }
    Ok(ControlFlow::Continue(count))
}

#[cfg(test)]
mod tests;
