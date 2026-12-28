/// Which page of an answer a listing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListedPage {
    /// Whether to show what the answer says of the whole, once for a walk over every page.
    pub header: bool,
    /// Whether to show the token of the next page, when the caller asks for one page.
    pub next_token: bool,
}
