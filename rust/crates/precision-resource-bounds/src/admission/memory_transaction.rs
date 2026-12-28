use std::sync::Mutex;

use super::memory_change::MemoryChange;
use super::memory_scope::MemoryScope;
use super::usage_root::UsageRoot;
use super::usage_state::UsageState;
use super::{ResourceRun, ResourceRunError, ResourceUsage};
use crate::ResourceBound;

/// Validates every inherited scope before committing any account delta.
pub(super) fn transact(
    usage: &ResourceUsage,
    requester: &ResourceRun,
    enclosing: Option<&ResourceRun>,
    context: Option<&ResourceRun>,
    change: MemoryChange,
) -> Result<(), ResourceRunError> {
    if matches!(
        change,
        MemoryChange::Check { .. } | MemoryChange::Retain { .. } | MemoryChange::LiveAdd { .. }
    ) {
        usage.validate_composite_execution(requester, enclosing, context)?;
    }
    let producer = usage.producer();
    let binding = match producer {
        Some(run) => Some(
            run.producer_memory()
                .ok_or_else(|| requester.refuse(ResourceRunError::MemoryAccountMismatch))?,
        ),
        None => None,
    };
    usage.validate_requester(requester)?;
    let root = usage.root();
    let gate = root
        .gate
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let local = account(root, producer);
    {
        let state = local
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(producer) = producer {
            validate(producer, &state, change)?;
        }
        if let Some(enclosing) = enclosing {
            validate(enclosing, &state, change)?;
        }
        validate(requester, &state, change)?;
        if let Some(context) = context {
            validate(context, &state, change)?;
        }
    }
    if let Some(binding) = binding {
        for scope in &binding.ancestors {
            let state = account(root, scope.account.as_ref())
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            validate(&scope.facade, &state, change)?;
        }
    }
    if matches!(change, MemoryChange::Check { .. }) {
        drop(gate);
        return Ok(());
    }
    {
        let mut state = local
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        apply(&mut state, change);
    }
    if let Some(binding) = binding {
        for (index, scope) in binding.ancestors.iter().enumerate() {
            if binding
                .ancestors
                .iter()
                .take(index)
                .any(|prior| same_account(prior, scope))
            {
                continue;
            }
            let mut state = account(root, scope.account.as_ref())
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            apply(&mut state, change);
        }
    }
    drop(gate);
    Ok(())
}

fn account<'a>(root: &'a UsageRoot, producer: Option<&'a ResourceRun>) -> &'a Mutex<UsageState> {
    producer.map_or(&root.state, ResourceRun::producer_local)
}

fn same_account(first: &MemoryScope, second: &MemoryScope) -> bool {
    match (&first.account, &second.account) {
        (Some(first), Some(second)) => first.same_run(second),
        (None, None) => true,
        _ => false,
    }
}

/// Transfers exclusively prepared live bytes without consuming another admission.
#[expect(
    clippy::expect_used,
    reason = "a transfer moves bytes the account already admitted, so neither side can overflow"
)]
pub(super) fn seal_prepared(
    root: &UsageRoot,
    producer: Option<&ResourceRun>,
    binding: Option<&super::producer_memory_binding::ProducerMemoryBinding>,
    bytes: u64,
) {
    let gate = root
        .gate
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let transfer = |state: &mut UsageState| {
        state.live = state
            .live
            .checked_sub(bytes)
            .expect("prepared live bytes remain owned");
        state.retained = state
            .retained
            .checked_add(bytes)
            .expect("prepared transfer conserves admitted bytes");
    };
    {
        let mut state = account(root, producer)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        transfer(&mut state);
    }
    if let Some(binding) = binding {
        for (index, scope) in binding.ancestors.iter().enumerate() {
            if binding
                .ancestors
                .iter()
                .take(index)
                .any(|prior| same_account(prior, scope))
            {
                continue;
            }
            let mut state = account(root, scope.account.as_ref())
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            transfer(&mut state);
        }
    }
    drop(gate);
}

fn validate(
    run: &ResourceRun,
    state: &UsageState,
    change: MemoryChange,
) -> Result<(), ResourceRunError> {
    if let MemoryChange::LiveRelease { bytes } = change {
        return if state.live >= bytes {
            Ok(())
        } else {
            Err(ResourceRunError::MemoryAccountMismatch)
        };
    }
    let total = run.checked_total(ResourceBound::PassMemory, state.retained, state.live)?;
    match change {
        MemoryChange::Check { additional } => {
            run.checked_total(ResourceBound::PassMemory, total, additional)?;
        }
        MemoryChange::Retain { additional } => {
            run.checked_total(ResourceBound::PassMemory, total, additional)?;
            run.checked_total(ResourceBound::PassMemory, state.retained, additional)?;
        }
        MemoryChange::LiveAdd { additional, owned } => {
            run.checked_total(ResourceBound::PassMemory, total, additional)?;
            run.checked_total(ResourceBound::PassMemory, state.live, additional)?;
            run.checked_total(ResourceBound::PassMemory, owned, additional)?;
        }
        MemoryChange::LiveRelease { .. } => {}
        MemoryChange::Adopt { bytes } => {
            if state.live.checked_sub(bytes).is_none() {
                return Err(ResourceRunError::MemoryAccountMismatch);
            }
            run.checked_total(ResourceBound::PassMemory, state.retained, bytes)?;
        }
    }
    Ok(())
}

fn apply(state: &mut UsageState, change: MemoryChange) {
    match change {
        MemoryChange::Check { .. } => {}
        MemoryChange::Retain { additional } => {
            state.retained = state.retained.wrapping_add(additional);
        }
        MemoryChange::LiveAdd { additional, .. } => {
            state.live = state.live.wrapping_add(additional);
        }
        MemoryChange::LiveRelease { bytes } => state.live = state.live.wrapping_sub(bytes),
        MemoryChange::Adopt { bytes } => {
            state.live = state.live.wrapping_sub(bytes);
            state.retained = state.retained.wrapping_add(bytes);
        }
    }
}
