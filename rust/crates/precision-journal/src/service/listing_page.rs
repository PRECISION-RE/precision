/// One page of a listing, with the binding it was read under: a later page must present the same binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingPage<B, T> {
    /// Binding of the listing: the revision for cross-namespace listings, a content digest for one namespace.
    pub binding: B,
    /// Items of the page, in key order, at most the requested limit.
    pub items: Vec<T>,
}
