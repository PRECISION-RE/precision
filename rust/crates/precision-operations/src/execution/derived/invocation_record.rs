use super::super::Operations;
use crate::{InvocationObservation, NativeProducerError, OperationError};
use precision_store::Store;
use precision_version_control::VersionControl;

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(super) fn record_invocation(
        &self,
        observation: InvocationObservation,
    ) -> Result<(), OperationError> {
        let mut session = Self::lock(&self.invocations);
        let (owner, context) = self.retention_scope();
        session.record(observation, |observations, observation| {
            let additional = usize::from(!observations.contains_key(&observation.namespace));
            context
                .resources()
                .checked_total(
                    precision_resource_bounds::ResourceBound::EntryCount,
                    observations.len() as u64,
                    additional as u64,
                )
                .map_err(precision_pass_host::PassStop::from)
                .map_err(NativeProducerError::from)?;
            crate::native::admit_observations(observations, observation, &context)?;
            context.checkpoint().map_err(NativeProducerError::from)?;
            owner
                .validate_publication()
                .map_err(precision_pass_host::PassStop::from)
                .map_err(NativeProducerError::from)?;
            Ok(())
        })
    }
}
