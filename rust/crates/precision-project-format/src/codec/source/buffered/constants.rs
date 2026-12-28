// Generic buffered acquisition retains the owned JSON decoder's container budget.
pub(in crate::codec) const BUFFERED_RECURSION_LIMIT: usize = 128;
pub(super) const NUMBER_MEMBER: &str = "$serde_json::private::Number";
