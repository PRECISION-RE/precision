use std::cmp::Ordering;

/// Where the members of one object go in its canonical form.
#[derive(Debug)]
pub(super) struct MemberOrder {
    /// Positions of the members written, in canonical name order.
    pub(super) written: Vec<usize>,
    /// Positions of the later members of a repeated name, which are dropped.
    pub(super) dropped: Vec<usize>,
}

impl MemberOrder {
    /// Order of the members named `names`, in serialization order.
    pub(super) fn of<N: AsRef<str>>(names: &[N]) -> Self {
        let name = |position: usize| names.get(position).map_or("", AsRef::as_ref);
        let mut positions: Vec<usize> = (0..names.len()).collect();
        // A stable sort keeps the first member of a repeated name ahead of the later ones.
        positions.sort_by(|&left, &right| compare(name(left), name(right)));
        let mut written = Vec::with_capacity(positions.len());
        let mut dropped = Vec::new();
        for position in positions {
            match written.last() {
                Some(&last) if name(last) == name(position) => dropped.push(position),
                _ => written.push(position),
            }
        }
        Self { written, dropped }
    }

    /// Whether the members named `names` are already in canonical order, each name once.
    pub(super) fn is_canonical<N: AsRef<str>>(names: &[N]) -> bool {
        names.is_sorted_by(|left, right| compare(left.as_ref(), right.as_ref()) == Ordering::Less)
    }
}

/// The order of RFC 8785: by the UTF-16 code units of the names.
fn compare(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}
