use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use precision_error_cause::Cause;

use super::diagnostic::Diagnostic;

#[derive(Debug, thiserror::Error)]
#[error("the outer operation failed")]
struct Owner(#[source] Cause<Box<Diagnostic>>);

#[test]
fn immediate_source_borrows_the_original_cause_and_drops_once() {
    let drops = Arc::new(AtomicUsize::new(0));
    let pointer = Box::new(Diagnostic(Arc::clone(&drops)));
    let address = std::ptr::from_ref(pointer.as_ref());
    let owner = Owner(pointer.into());
    let source = owner.0.as_ref();
    assert_eq!(std::ptr::from_ref(source), address);
    let source = owner.source().unwrap();
    assert_eq!(
        std::ptr::from_ref(source.downcast_ref::<Diagnostic>().unwrap()),
        address
    );
    assert!(!source.is::<Box<Diagnostic>>());
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(owner);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn dynamic_boxes_retain_metadata_and_exactly_once_destruction() {
    let drops = Arc::new(AtomicUsize::new(0));
    let pointer: Box<dyn Error + Send + Sync> = Box::new(Diagnostic(Arc::clone(&drops)));
    let address = std::ptr::from_ref(pointer.downcast_ref::<Diagnostic>().unwrap());
    let cause = Cause::from(pointer);
    assert_eq!(
        std::ptr::from_ref(cause.downcast_ref::<Diagnostic>().unwrap()),
        address
    );
    let recovered = cause.into_inner();
    assert_eq!(
        std::ptr::from_ref(recovered.downcast_ref::<Diagnostic>().unwrap()),
        address
    );
    drop(recovered);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn shared_non_clone_causes_keep_aliases_and_drop_after_the_last_owner() {
    let drops = Arc::new(AtomicUsize::new(0));
    let pointer: Arc<dyn Error + Send + Sync> = Arc::new(Diagnostic(Arc::clone(&drops)));
    let alias = Arc::clone(&pointer);
    let cause = Cause::from(pointer);
    let retained = cause.clone();
    assert_eq!(Arc::strong_count(&alias), 3);
    assert!(Arc::ptr_eq(&alias, &retained.into_inner()));
    let recovered = cause.into_inner();
    assert!(Arc::ptr_eq(&alias, &recovered));
    assert!(recovered.is::<Diagnostic>());
    drop(recovered);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(alias);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn transparent_formatting_preserves_each_formatter_flag() {
    let pointer = Box::new(Diagnostic(Arc::new(AtomicUsize::new(0))));
    let cause = Cause::from(pointer);
    assert_eq!(format!("{cause}"), format!("{}", &*cause));
    assert_eq!(format!("{cause:#}"), format!("{:#}", &*cause));
    assert_eq!(format!("{cause:*>30.7}"), format!("{:*>30.7}", &*cause));
    assert_eq!(format!("{cause:<30}"), format!("{:<30}", &*cause));
    assert_eq!(format!("{cause:^30}"), format!("{:^30}", &*cause));
    assert_eq!(format!("{cause:+030}"), format!("{:+030}", &*cause));
    assert_eq!(format!("{cause:-030}"), format!("{:-030}", &*cause));
    assert_eq!(format!("{cause:?}"), format!("{:?}", &*cause));
    assert_eq!(format!("{cause:#?}"), format!("{:#?}", &*cause));
    assert_eq!(format!("{cause:x?}"), format!("{:x?}", &*cause));
    assert_eq!(format!("{cause:X?}"), format!("{:X?}", &*cause));
}

#[test]
fn send_and_sync_follow_the_original_pointer() {
    fn requires_send_sync<T: Send + Sync>() {}
    requires_send_sync::<Cause<Box<dyn Error + Send + Sync>>>();
    requires_send_sync::<Cause<Arc<dyn Error + Send + Sync>>>();
}
