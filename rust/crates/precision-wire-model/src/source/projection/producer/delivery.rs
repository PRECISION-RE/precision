use crate::SourceVisitor;
use crate::traversal::root_protocol::RootDelivery;

pub(super) type SourceProjectionDelivery<'call, 'root, 'visitor> = (
    &'call mut RootDelivery<'root>,
    &'call mut SourceVisitor<'visitor>,
);
