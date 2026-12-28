use std::cmp::Ordering;
use std::ops::ControlFlow;

use super::constants::{CLOSE_OBJECT, COLON, COMMA, OPEN_OBJECT};
use super::emitter::Emitter;
use super::order::compare_names;
use crate::codec::EmissionError;
use precision_wire_model::{
    Projection, WireNode, WireObject, WireText, WireValue, try_project, try_project_in,
    try_visit_represented_members, try_visit_represented_members_in,
};

/// Emits one member occurrence of the object being written.
type MemberVisit<'visit, Object> =
    dyn FnMut(&mut Object, WireText<'_>, &dyn WireValue) -> Result<(), EmissionError> + 'visit;

impl Emitter<'_, '_> {
    /// Writes members in canonical name order, keeping the first occurrence of each name.
    ///
    /// Member names are reacquired by replay rather than retained between traversals.
    pub(super) fn object(&mut self, object: &dyn WireObject) -> Result<(), EmissionError> {
        self.write(OPEN_OBJECT)?;
        let mut previous = None;
        let mut first = true;
        while let Some(occurrence) = self.next_occurrence(object, previous)? {
            let found =
                self.visit_occurrence(object, occurrence, &mut |emitter, name, child| {
                    emitter.object_member(name, child, &mut first)
                })?;
            if !found {
                return Err(EmissionError::ReplayChanged);
            }
            previous = Some(occurrence);
        }
        self.write(CLOSE_OBJECT)
    }

    pub(super) fn object_member(
        &mut self,
        name: WireText<'_>,
        child: &dyn WireValue,
        first: &mut bool,
    ) -> Result<(), EmissionError> {
        let context = self.context;
        let mut consume = |node: WireNode<'_>| {
            if !std::mem::replace(first, false) {
                self.write(COMMA)?;
            }
            self.text(name)?;
            self.write(COLON)?;
            self.node(node)?;
            Ok(ControlFlow::Continue(()))
        };
        let projected = match context {
            Some(context) => try_project_in(context, child, &mut consume),
            None => try_project(child, &mut consume),
        }?;
        match projected {
            Projection::Completed => Ok(()),
            Projection::Stopped => Err(EmissionError::Stopped),
        }
    }

    /// Occurrence index of the smallest name after the previous emitted member.
    fn next_occurrence(
        &mut self,
        object: &dyn WireObject,
        previous: Option<usize>,
    ) -> Result<Option<usize>, EmissionError> {
        let mut selected = None;
        let mut index = 0_usize;
        let context = self.context;
        let mut consume = |name: WireText<'_>, _: &dyn WireValue| {
            self.checkpoint()?;
            let occurrence = index;
            index += 1;
            let after_previous = match previous {
                None => true,
                Some(previous) => {
                    self.compare_to_occurrence(object, previous, name)? == Ordering::Greater
                }
            };
            let before_selected = match selected {
                None => true,
                Some(best) => self.compare_to_occurrence(object, best, name)? == Ordering::Less,
            };
            if after_previous && before_selected {
                selected = Some(occurrence);
            }
            Ok::<_, EmissionError>(ControlFlow::Continue(()))
        };
        let projected = match context {
            Some(context) => try_visit_represented_members_in(context, object, &mut consume),
            None => try_visit_represented_members(object, &mut consume),
        }?;
        if precision_wire_model::projection_checkpoint()
            .map_err(EmissionError::Projection)?
            .is_break()
        {
            return Err(EmissionError::Stopped);
        }
        match projected {
            Projection::Completed => Ok(selected),
            Projection::Stopped => Err(EmissionError::Stopped),
        }
    }

    /// Orders a name against a member name reacquired by replay.
    fn compare_to_occurrence(
        &mut self,
        object: &dyn WireObject,
        occurrence: usize,
        name: WireText<'_>,
    ) -> Result<Ordering, EmissionError> {
        let mut ordering = Ordering::Equal;
        if !self.visit_occurrence(object, occurrence, &mut |emitter, other, _| {
            let context = emitter.context;
            ordering = compare_names(name, other, context, &mut || {
                if emitter.checkpoint().is_ok() {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })?;
            Ok(())
        })? {
            return Err(EmissionError::ReplayChanged);
        }
        Ok(ordering)
    }

    /// Visits one member and stops that local search after its consumer completes.
    fn visit_occurrence(
        &mut self,
        object: &dyn WireObject,
        target: usize,
        visit: &mut MemberVisit<'_, Self>,
    ) -> Result<bool, EmissionError> {
        let mut index = 0_usize;
        let mut found = false;
        let context = self.context;
        let mut consume = |name: WireText<'_>, child: &dyn WireValue| {
            self.checkpoint()?;
            let occurrence = index;
            index += 1;
            if occurrence == target {
                found = true;
                visit(self, name, child)?;
                Ok::<_, EmissionError>(ControlFlow::Break(()))
            } else {
                Ok(ControlFlow::Continue(()))
            }
        };
        let projected = match context {
            Some(context) => try_visit_represented_members_in(context, object, &mut consume),
            None => try_visit_represented_members(object, &mut consume),
        }?;
        if precision_wire_model::projection_checkpoint()
            .map_err(EmissionError::Projection)?
            .is_break()
        {
            return Err(EmissionError::Stopped);
        }
        match projected {
            Projection::Completed => Ok(found),
            Projection::Stopped if found => Ok(true),
            Projection::Stopped => Err(EmissionError::Stopped),
        }
    }
}
