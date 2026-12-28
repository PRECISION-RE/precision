use derive_more::{AsRef, Debug, Deref, Display};

/// Owns a cause pointer while exposing its original target directly.
///
/// This storage type is not an error and preserves the pointer on extraction.
///
/// ```compile_fail
/// fn requires_error<T: std::error::Error>() {}
/// requires_error::<precision_error_cause::Cause<Box<std::io::Error>>>();
/// ```
///
/// Pointer capabilities do not grant thread safety to a non-Send target.
///
/// ```compile_fail
/// fn requires_send<T: Send>() {}
/// requires_send::<precision_error_cause::Cause<Box<std::rc::Rc<()>>>>();
/// ```
#[derive(AsRef, Clone, Debug, Deref, Display)]
#[as_ref(forward)]
#[debug("{_0:?}")]
#[deref(forward)]
pub struct Cause<Pointer>(Pointer);

impl<Pointer> From<Pointer> for Cause<Pointer> {
    fn from(pointer: Pointer) -> Self {
        Self(pointer)
    }
}

impl<Pointer> Cause<Pointer> {
    /// Recovers the original pointer by value.
    #[must_use]
    pub fn into_inner(self) -> Pointer {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::Arc;

    use super::Cause;

    #[test]
    fn boxed_pointer_round_trip_retains_allocation_and_target() {
        let pointer = Box::new(std::io::Error::other("native failure"));
        let address = std::ptr::from_ref(pointer.as_ref());
        let cause = Cause::from(pointer);
        assert_eq!(std::ptr::from_ref(cause.as_ref()), address);
        let recovered = cause.into_inner();
        assert_eq!(std::ptr::from_ref(recovered.as_ref()), address);
        assert_eq!(recovered.to_string(), "native failure");
    }

    #[test]
    fn non_clone_dynamic_payload_retains_shared_identity() {
        let pointer: Arc<dyn Error + Send + Sync> =
            Arc::new(std::io::Error::other("shared failure"));
        let alias = Arc::clone(&pointer);
        let cause = Cause::from(pointer);
        let retained = cause.clone();
        assert!(cause.is::<std::io::Error>());
        assert_eq!(Arc::strong_count(&alias), 3);
        assert!(Arc::ptr_eq(&alias, &retained.into_inner()));
        assert!(Arc::ptr_eq(&alias, &cause.into_inner()));
        assert_eq!(Arc::strong_count(&alias), 1);
    }

    #[test]
    fn sized_shared_pointer_round_trip_preserves_its_original_alias() {
        let pointer = Arc::new(std::io::Error::other("typed shared failure"));
        let alias = Arc::clone(&pointer);
        let cause = Cause::from(pointer);
        let retained = cause.clone();
        assert!(Arc::ptr_eq(&alias, &retained.into_inner()));
        assert!(Arc::ptr_eq(&alias, &cause.into_inner()));
        assert_eq!(Arc::strong_count(&alias), 1);
    }
}
