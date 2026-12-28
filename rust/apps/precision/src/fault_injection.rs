//! The hidden option that aborts the process at a named cut point of a transaction or of a checkpoint.

use std::sync::Arc;

use precision_cut_points::{AbortAt, CutHook};
use precision_project::{OpenOptions, named_cut_point};
use precision_version_control_gix::GixVersionControl;

use crate::arguments::GlobalArguments;
use crate::error::ApplicationError;

/// Installs the abort hook the option names, if it names one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FaultInjection;

impl FaultInjection {
    /// The hook of the cut point named by the option.
    fn hook(globals: &GlobalArguments) -> Result<Option<Arc<dyn CutHook>>, ApplicationError> {
        let Some(name) = globals.fault_injection_cut_point.as_deref() else {
            return Ok(None);
        };
        let point = named_cut_point(name).ok_or_else(|| ApplicationError::UnknownCutPoint {
            name: name.to_owned(),
        })?;
        Ok(Some(Arc::new(AbortAt::new(point))))
    }

    /// The options of opening the project, with the hook installed from the start of the opening.
    pub(crate) fn options(
        globals: &GlobalArguments,
        merge_driver_command: String,
    ) -> Result<OpenOptions, ApplicationError> {
        let builder = OpenOptions::builder()
            .tracking_level(globals.tracking_level.into())
            .bounds(*globals.settings.bounds())
            .merge_driver_command(merge_driver_command);
        Ok(match Self::hook(globals)? {
            Some(hook) => builder.cut_hook(hook).build(),
            None => builder.build(),
        })
    }

    /// The connector consulting the hook at its cut points.
    pub(crate) fn connector(
        globals: &GlobalArguments,
        connector: GixVersionControl,
    ) -> Result<GixVersionControl, ApplicationError> {
        Ok(match Self::hook(globals)? {
            Some(hook) => connector.with_cut_hook(hook),
            None => connector,
        })
    }
}
