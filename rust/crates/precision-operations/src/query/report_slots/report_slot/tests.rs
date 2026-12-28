use std::sync::Arc;

use super::ReportSlot;

#[test]
fn a_waiting_checkpoint_leaves_the_report_available_and_may_release_the_reader() {
    let slot = ReportSlot::<u8>::default();
    let mut reading = Some(slot.read_turn(|| Ok::<(), ()>(())).unwrap());
    let latest = Arc::new(7);
    slot.set_latest(&latest);

    let result = slot.read_turn(|| {
        assert!(slot.state.try_lock().is_ok());
        assert_eq!(slot.latest().as_ref(), Some(&latest));
        drop(reading.take());
        Ok::<(), ()>(())
    });

    assert!(result.is_ok());
    assert!(reading.is_none());
}
