/// The client's offer constrained by the server's response limit.
pub(crate) fn effective_response_capacity(configured: u64, requested: Option<u64>) -> u64 {
    requested.map_or(configured, |budget| budget.min(configured))
}

#[cfg(test)]
mod tests {
    use super::effective_response_capacity;

    #[test]
    fn effective_capacity_obeys_both_server_and_client_limits() {
        assert_eq!(effective_response_capacity(10, None), 10);
        assert_eq!(effective_response_capacity(10, Some(0)), 0);
        assert_eq!(effective_response_capacity(10, Some(7)), 7);
        assert_eq!(effective_response_capacity(10, Some(11)), 10);
    }
}
