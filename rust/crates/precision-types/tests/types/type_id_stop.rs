use std::ops::ControlFlow;

use precision_types::TypeId;
use precision_wire_model::{Projection, project};

#[test]
fn type_id_forwards_its_identity_root_and_stops_at_its_single_delivery() {
    let identifier = TypeId::from_digest([5; 32]);
    let mut deliveries = 0;
    let projected = project(&identifier, &mut |_| {
        deliveries += 1;
        ControlFlow::Break(())
    });
    assert!(
        matches!(projected, Ok(Projection::Stopped)),
        "a type identifier stopped at its delivery projects as stopped, got {projected:?}"
    );
    assert_eq!(
        deliveries, 1,
        "a stopped type identifier delivers exactly once"
    );
}
