use precision_claims::{ReadCertificate, ReadObservation};
use precision_pass_host::PassContext;

/// Read observations retained under their original cumulative account and deadline.
///
/// ```compile_fail
/// fn duplicate(certificate: &precision_journal::AdmittedReadCertificate) {
///     let _: precision_journal::AdmittedReadCertificate = certificate.clone();
/// }
/// ```
#[derive(Debug)]
pub struct AdmittedReadCertificate {
    certificate: ReadCertificate,
    context: PassContext,
}

impl AdmittedReadCertificate {
    pub(super) const fn new(certificate: ReadCertificate, context: PassContext) -> Self {
        Self {
            certificate,
            context,
        }
    }

    /// Original observations in semantic selector and witness order.
    #[must_use]
    pub fn observations(&self) -> &[ReadObservation] {
        self.certificate.observations()
    }

    pub(super) fn into_parts(self) -> (ReadCertificate, PassContext) {
        (self.certificate, self.context)
    }
}

impl precision_wire_model::WireValue for AdmittedReadCertificate {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.certificate, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::AdmittedReadCertificate;

    #[test]
    fn admitted_certificate_can_cross_the_native_thread_boundary() {
        fn requires_send_and_sync<T: Send + Sync>() {}
        requires_send_and_sync::<AdmittedReadCertificate>();
    }
}
