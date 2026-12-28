use std::ops::ControlFlow;

use super::{NodeVisitor, WireValue};

/// A shared reference projects exactly as its referent.
impl<T: WireValue + ?Sized> WireValue for &T {
    fn is_absent_option(&self) -> bool {
        (**self).is_absent_option()
    }

    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        (**self).visit_root(visitor)
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use crate::{Projection, WireNode, WireText, project};

    #[test]
    fn shared_reference_delivers_the_referent_node() {
        let label: &str = "label";
        let mut delivered = None;
        let outcome = project(&label, &mut |node| {
            delivered = Some(matches!(node, WireNode::Text(WireText::Utf8("label"))));
            ControlFlow::Continue(())
        });
        assert_eq!(outcome.unwrap(), Projection::Completed);
        assert_eq!(delivered, Some(true));
    }
}
