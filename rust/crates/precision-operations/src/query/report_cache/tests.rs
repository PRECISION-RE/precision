use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::ReportCache;

fn bounds(count: u64, memory: u64) -> ResourceBounds {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::QueryReports, count);
    bounds.set_limit(ResourceBound::QueryReportMemory, memory);
    bounds
}

#[test]
fn the_least_recently_used_value_leaves_first_when_the_count_is_reached() {
    let bounds = bounds(2, 100);
    let mut cache = ReportCache::default();
    cache.keep("a", 1, 1, &bounds);
    cache.keep("b", 2, 1, &bounds);
    assert_eq!(cache.get(&"a"), Some(1));

    cache.keep("c", 3, 1, &bounds);

    assert_eq!(cache.get(&"b"), None);
    assert_eq!(cache.get(&"a"), Some(1));
    assert_eq!(cache.get(&"c"), Some(3));
}

#[test]
fn values_leave_until_the_new_one_fits_the_memory_bound() {
    let bounds = bounds(8, 10);
    let mut cache = ReportCache::default();
    cache.keep("a", 1, 4, &bounds);
    cache.keep("b", 2, 4, &bounds);

    assert!(cache.keep("c", 3, 7, &bounds));

    assert_eq!(cache.get(&"a"), None);
    assert_eq!(cache.get(&"b"), None);
    assert_eq!(cache.get(&"c"), Some(3));
}

#[test]
fn a_value_beyond_the_memory_bound_and_a_count_of_zero_keep_nothing() {
    let mut cache = ReportCache::default();

    assert!(!cache.keep("a", 1, 11, &bounds(8, 10)));
    assert!(!cache.keep("b", 2, 1, &bounds(0, 10)));

    assert_eq!(cache.get(&"a"), None);
    assert_eq!(cache.get(&"b"), None);
}

#[test]
fn a_replaced_or_removed_value_frees_its_bytes() {
    let bounds = bounds(8, 10);
    let mut cache = ReportCache::default();
    cache.keep("a", 1, 8, &bounds);
    cache.keep("a", 2, 3, &bounds);
    cache.keep("b", 3, 7, &bounds);
    assert_eq!(cache.get(&"a"), Some(2));

    cache.remove(&"b");
    cache.keep("c", 4, 7, &bounds);

    assert_eq!(cache.get(&"a"), Some(2));
    assert_eq!(cache.get(&"c"), Some(4));
}
