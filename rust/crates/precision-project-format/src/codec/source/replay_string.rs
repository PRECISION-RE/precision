/// A member name from either source traversal.
pub(super) enum ReplayString<'source> {
    Original(justjson::JsonString<'source>),
    Checked(justjson::CheckedString<'source>),
}
