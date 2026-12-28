use std::collections::BTreeSet;

use super::error::PassRefusal;
use super::pass_trigger::PassTrigger;
use crate::identity::{PassIdentity, PassOrigin};

/// Which passes the host admits to run.
///
/// The normal selection admits every pass that is not in the disabled set. Safe mode narrows it to the built-in
/// passes a client requested; the disabled set applies in both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassSelection {
    safe_mode: bool,
    disabled: BTreeSet<PassIdentity>,
}

impl PassSelection {
    /// The selection that admits every pass.
    #[must_use]
    pub fn normal() -> Self {
        Self::default()
    }

    /// The selection of safe mode: built-in passes only, none started automatically.
    #[must_use]
    pub fn safe_mode() -> Self {
        Self {
            safe_mode: true,
            disabled: BTreeSet::new(),
        }
    }

    /// This selection with `identity` added to the disabled set.
    #[must_use]
    pub fn disabling(mut self, identity: PassIdentity) -> Self {
        self.disabled.insert(identity);
        self
    }

    /// This selection with every identity of `identities` added to the disabled set.
    #[must_use]
    pub fn disabling_all(mut self, identities: impl IntoIterator<Item = PassIdentity>) -> Self {
        self.disabled.extend(identities);
        self
    }

    /// Whether this selection is safe mode.
    #[must_use]
    pub const fn is_safe_mode(&self) -> bool {
        self.safe_mode
    }

    /// The disabled passes, in order.
    pub fn disabled(&self) -> impl Iterator<Item = &PassIdentity> {
        self.disabled.iter()
    }

    /// Admits a run of `identity` started by `trigger`.
    ///
    /// # Errors
    ///
    /// [`PassRefusal`] naming the first reason the run is not admitted: the pass is disabled, or safe mode
    /// excludes an extension, or safe mode excludes an automatic start.
    pub fn admit(&self, identity: &PassIdentity, trigger: PassTrigger) -> Result<(), PassRefusal> {
        if self.disabled.contains(identity) {
            return Err(PassRefusal::Disabled);
        }
        if self.safe_mode {
            if identity.origin() == PassOrigin::Extension {
                return Err(PassRefusal::ExtensionInSafeMode);
            }
            if trigger == PassTrigger::Automatic {
                return Err(PassRefusal::AutomaticInSafeMode);
            }
        }
        Ok(())
    }
}
