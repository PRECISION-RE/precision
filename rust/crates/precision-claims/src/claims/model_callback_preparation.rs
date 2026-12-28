use std::ops::ControlFlow;

use precision_wire_model::{ProjectionError, ScratchGrant};

pub(super) fn sizes<State, Input, Output, Callback, Constructor>(
    _: Constructor,
) -> Result<(u64, u64), ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
    Callback: FnMut(Input) -> Output,
{
    let resident = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<Output>(),
                size_of::<ControlFlow<()>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    }?;
    let setup = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<State>(),
                size_of::<State>(),
                size_of::<fn(State) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }?;
    Ok((resident, setup))
}

#[cfg(test)]
mod tests {
    use std::{convert::Infallible, ops::ControlFlow};

    use precision_wire_model::ScratchGrant;

    fn callback(_: ()) -> impl FnMut(()) -> Result<ControlFlow<(), [u8; 64]>, Infallible> {
        |()| Ok(ControlFlow::Continue([0; 64]))
    }

    #[test]
    fn resident_size_includes_the_actual_continuation_value() {
        let (resident, _) =
            super::sizes::<_, (), Result<ControlFlow<(), [u8; 64]>, Infallible>, _, _>(callback)
                .unwrap();
        let actual = callback(());
        let expected = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of_val(&actual),
                size_of::<Result<ControlFlow<(), [u8; 64]>, Infallible>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
        .unwrap();
        assert_eq!(resident, expected);
    }
}
