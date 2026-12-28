/// Where one pointer field of a `FuncInfo` table points, in the coordinates of the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuncInfoTarget<T> {
    /// A location inside the bytes that the table is read from, at this byte offset of those bytes.
    Local(usize),
    /// A location that the caller names, outside the table's bytes.
    Remote(T),
}
