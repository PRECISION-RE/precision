use super::canonical_sink::CanonicalSink;

/// Destination of a value that is written only so that its invalid content is refused.
#[derive(Debug, Clone, Copy)]
pub(super) struct Discard;

impl CanonicalSink for Discard {
    fn accept(&mut self, _: &[u8]) {}
}
