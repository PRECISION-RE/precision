use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::ReportSlots;

#[test]
fn identical_parameters_share_one_slot_while_it_is_held_or_its_report_lives() {
    let slots = ReportSlots::<u8, u8>::default();
    let report = Arc::new(7);
    let first = slots.slot(&1);
    assert!(Arc::ptr_eq(&first, &slots.slot(&1)));
    assert!(!Arc::ptr_eq(&first, &slots.slot(&2)));

    first.set_latest(&report);
    drop(first);

    assert_eq!(slots.slot(&1).latest(), Some(report));
}

#[test]
fn a_slot_nobody_holds_is_dropped_with_its_report() {
    let slots = ReportSlots::<u8, u8>::default();
    let report = Arc::new(7);
    slots.slot(&1).set_latest(&report);
    drop(report);

    slots.slot(&2);

    let kept = slots.slots.lock().unwrap().contains_key(&1);
    assert!(!kept);
    assert_eq!(slots.slot(&1).latest(), None);
}

#[test]
fn a_report_in_memory_is_found_while_another_query_reads() {
    let slots = ReportSlots::<u8, u8>::default();
    let report = Arc::new(7);
    let slot = slots.slot(&1);
    slot.set_latest(&report);

    let turn = slot.read_turn(|| Ok::<(), ()>(())).unwrap();

    assert_eq!(slots.slot(&1).latest(), Some(report));
    drop(turn);
}

#[test]
fn a_wait_ends_with_the_refusal_of_its_checkpoint() {
    let slots = ReportSlots::<u8, u8>::default();
    let slot = slots.slot(&1);
    let _turn = slot.read_turn(|| Ok::<(), ()>(())).unwrap();
    let mut waits = 0;

    let refused = slot.read_turn(|| {
        waits += 1;
        if waits < 3 { Ok(()) } else { Err("spent") }
    });

    assert_eq!(refused.map(drop), Err("spent"));
    assert_eq!(waits, 3);
}

#[test]
fn a_query_that_waits_takes_the_turn_once_it_is_given_back() {
    let slots = ReportSlots::<u8, u8>::default();
    let slot = slots.slot(&1);
    let turn = slot.read_turn(|| Ok::<(), ()>(())).unwrap();
    let (waiting, waits) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let other = Arc::clone(&slot);

    let waiter = thread::spawn(move || {
        let _turn = other.read_turn(|| waiting.send(())).unwrap();
        done.send(()).unwrap();
    });

    waits.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(finished.recv_timeout(Duration::from_millis(30)).is_err());
    drop(turn);
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    waiter.join().unwrap();
}
