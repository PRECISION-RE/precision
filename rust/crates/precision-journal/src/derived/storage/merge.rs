//! Ordered merge of key-ordered lists: the one way rows of several families are put into one key order.

use std::iter::Peekable;
use std::vec::IntoIter;

/// The entries of `lists`, each already in the order of its `key`, merged into that order, at most `limit` of them.
///
/// The merge reads one head per list and keeps no more than the entries it returns, so a page over several families
/// holds at most `limit` entries per family and never sorts the concatenation. Entries of equal key keep the order
/// of their lists.
pub(super) fn merge_by_key<T>(
    lists: Vec<Vec<T>>,
    key: impl Fn(&T) -> &[u8],
    limit: usize,
) -> Vec<T> {
    let mut heads: Vec<Peekable<IntoIter<T>>> = lists
        .into_iter()
        .map(|list| list.into_iter().peekable())
        .collect();
    let mut merged = Vec::new();
    while merged.len() < limit {
        let smallest = heads
            .iter_mut()
            .enumerate()
            .filter_map(|(position, head)| head.peek().map(|entry| (key(entry), position)))
            .min()
            .map(|(_, position)| position);
        let Some(entry) = smallest
            .and_then(|position| heads.get_mut(position))
            .and_then(Iterator::next)
        else {
            break;
        };
        merged.push(entry);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::merge_by_key;

    fn key(entry: &(Vec<u8>, char)) -> &[u8] {
        &entry.0
    }

    fn entry(key: u8, label: char) -> (Vec<u8>, char) {
        (vec![key], label)
    }

    fn lists() -> Vec<Vec<(Vec<u8>, char)>> {
        vec![
            vec![entry(1, 'a'), entry(4, 'b'), entry(4, 'c')],
            vec![entry(2, 'd'), entry(4, 'e')],
            vec![],
            vec![entry(0, 'f'), entry(9, 'g')],
        ]
    }

    fn labels(merged: &[(Vec<u8>, char)]) -> String {
        merged.iter().map(|(_, label)| *label).collect()
    }

    #[test]
    fn lists_merge_into_key_order_and_equal_keys_keep_the_order_of_their_lists() {
        assert_eq!(labels(&merge_by_key(lists(), key, usize::MAX)), "fadbceg");
    }

    #[test]
    fn the_merge_stops_at_the_limit_with_the_smallest_keys() {
        assert_eq!(labels(&merge_by_key(lists(), key, 3)), "fad");
        assert_eq!(labels(&merge_by_key(lists(), key, 0)), "");
    }

    #[test]
    fn no_lists_and_empty_lists_merge_to_nothing() {
        assert_eq!(
            labels(&merge_by_key(
                Vec::<Vec<(Vec<u8>, char)>>::new(),
                key,
                usize::MAX
            )),
            ""
        );
        assert_eq!(
            labels(&merge_by_key(
                vec![Vec::<(Vec<u8>, char)>::new()],
                key,
                usize::MAX
            )),
            ""
        );
    }
}
