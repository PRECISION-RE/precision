use std::collections::BTreeSet;

use crate::CoffSectionIndex;
use precision_pass_host::PassBudget;

use crate::comdat::{CoffComdatError, CoffComdatGraph, CoffComdatIssue};

pub(super) fn invalidate(
    invalid: &mut BTreeSet<CoffSectionIndex>,
    section: CoffSectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffComdatError> {
    if !invalid.contains(&section) {
        budget.charge_storage::<CoffSectionIndex>(0)?;
        invalid.insert(section);
    }
    Ok(())
}

pub(super) fn retain_issue(
    graph: &mut CoffComdatGraph<'_, '_>,
    issue: CoffComdatIssue,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffComdatError> {
    budget.charge::<CoffComdatIssue>(0)?;
    graph.issues.push(issue);
    Ok(())
}

pub(super) fn mark_issue(
    graph: &mut CoffComdatGraph<'_, '_>,
    invalid: &mut BTreeSet<CoffSectionIndex>,
    section: CoffSectionIndex,
    issue: CoffComdatIssue,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffComdatError> {
    invalidate(invalid, section, budget)?;
    retain_issue(graph, issue, budget)
}
