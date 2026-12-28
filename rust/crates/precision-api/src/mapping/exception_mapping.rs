use precision_binary_model::VirtualAddress;
use precision_contract::precision::analysis::v1 as wire;
use precision_cpp::{ExceptionCatch, ExceptionFunction, ExceptionVersion};
use precision_msvc::MsvcExceptionError;

pub(super) struct ExceptionMapping;

impl ExceptionMapping {
    pub(super) fn function(function: &ExceptionFunction) -> wire::StaticExceptionFunction {
        let version = match function.version {
            ExceptionVersion::Vc6 => wire::StaticExceptionVersion::STATIC_EXCEPTION_VERSION_VC6,
            ExceptionVersion::Vc7 => wire::StaticExceptionVersion::STATIC_EXCEPTION_VERSION_VC7,
            ExceptionVersion::Vc8 => wire::StaticExceptionVersion::STATIC_EXCEPTION_VERSION_VC8,
        };
        wire::StaticExceptionFunction {
            descriptor: function.descriptor.get(),
            version: version.into(),
            bbt_flags: function.bbt_flags,
            state_count: function.state_count,
            unwind_map: function.unwind_map.map(VirtualAddress::get),
            unwind: function
                .unwind
                .iter()
                .map(|entry| wire::StaticExceptionUnwind {
                    descriptor: entry.descriptor.get(),
                    state: entry.state.get(),
                    to_state: entry.to_state.get(),
                    action: entry.action.map(VirtualAddress::get),
                    ..Default::default()
                })
                .collect(),
            try_map: function.try_map.map(VirtualAddress::get),
            tries: function
                .tries
                .iter()
                .map(|region| wire::StaticExceptionTry {
                    descriptor: region.descriptor.get(),
                    low: region.low.get(),
                    high: region.high.get(),
                    catch_high: region.catch_high.get(),
                    handler_array: region.handler_array.get(),
                    catches: region.catches.iter().map(Self::catch).collect(),
                    ..Default::default()
                })
                .collect(),
            ip_map_count: function.ip_map_count,
            ip_map: function.ip_map.map(VirtualAddress::get),
            specification: function
                .specification
                .as_ref()
                .map(|specification| wire::StaticExceptionSpecification {
                    descriptor: specification.descriptor.get(),
                    type_array: specification.type_array.get(),
                    types: specification.types.iter().map(Self::catch).collect(),
                    ..Default::default()
                })
                .into(),
            flags: function.flags,
            registrations: function
                .registrations
                .iter()
                .map(|registration| wire::StaticExceptionRegistration {
                    instruction: registration.instruction.get(),
                    handler: registration.handler.get(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn catch(entry: &ExceptionCatch) -> wire::StaticExceptionCatch {
        wire::StaticExceptionCatch {
            descriptor: entry.descriptor.get(),
            adjectives: entry.adjectives,
            type_descriptor: entry.type_descriptor.map(VirtualAddress::get),
            decorated_name: entry.decorated_name.as_ref().map(ToString::to_string),
            object_displacement: entry.object_displacement,
            handler: entry.handler.map(VirtualAddress::get),
            ..Default::default()
        }
    }

    pub(super) fn diagnostic(error: &MsvcExceptionError) -> wire::StaticMsvcExceptionDiagnostic {
        use wire::__buffa::oneof::static_msvc_exception_diagnostic::Cause;
        let cause = match error {
            MsvcExceptionError::UnsupportedMachine { machine } => {
                Cause::UnsupportedMachine(u32::from(*machine))
            }
            MsvcExceptionError::Signature { magic } => Cause::Signature(*magic),
            MsvcExceptionError::NegativeCount {
                address,
                field,
                count,
            } => Cause::from(wire::StaticExceptionNegativeCount {
                address: address.get(),
                count: *count,
                field: counted_field(*field).into(),
                ..Default::default()
            }),
            MsvcExceptionError::StateRange {
                address,
                state,
                count,
            } => Cause::from(wire::StaticExceptionStateRange {
                address: address.get(),
                state: *state,
                count: *count,
                ..Default::default()
            }),
            MsvcExceptionError::UnwindOrder {
                address,
                state,
                to_state,
            } => Cause::from(wire::StaticExceptionUnwindOrder {
                address: address.get(),
                state: *state,
                to_state: *to_state,
                ..Default::default()
            }),
            MsvcExceptionError::TryRange {
                address,
                low,
                high,
                catch_high,
            } => Cause::from(wire::StaticExceptionTryRange {
                address: address.get(),
                low: *low,
                high: *high,
                catch_high: *catch_high,
                ..Default::default()
            }),
            MsvcExceptionError::UnlinkedTable { address } => {
                Cause::from(wire::StaticExceptionUnlinked {
                    address: address.get(),
                    ..Default::default()
                })
            }
        };
        wire::StaticMsvcExceptionDiagnostic {
            cause: Some(cause),
            ..Default::default()
        }
    }
}

/// The wire counted field of a refused `FuncInfo` count.
fn counted_field(field: precision_msvc::FuncInfoCount) -> wire::FuncInfoCount {
    match field {
        precision_msvc::FuncInfoCount::MaxState => wire::FuncInfoCount::FUNC_INFO_COUNT_MAX_STATE,
        precision_msvc::FuncInfoCount::TryBlocks => wire::FuncInfoCount::FUNC_INFO_COUNT_TRY_BLOCKS,
        precision_msvc::FuncInfoCount::Catches => wire::FuncInfoCount::FUNC_INFO_COUNT_CATCHES,
        precision_msvc::FuncInfoCount::SpecificationTypes => {
            wire::FuncInfoCount::FUNC_INFO_COUNT_SPECIFICATION_TYPES
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::VirtualAddress;
    use wire::__buffa::oneof::static_msvc_exception_diagnostic::Cause;

    #[test]
    fn an_unlinked_table_pointer_maps_to_its_own_wire_cause_with_its_address() {
        let address = VirtualAddress::new(0x0040_2000);

        let Some(Cause::Unlinked(unlinked)) =
            ExceptionMapping::diagnostic(&MsvcExceptionError::UnlinkedTable { address }).cause
        else {
            panic!("unlinked variant")
        };

        assert_eq!(unlinked.address, address.get());
    }

    #[test]
    fn exception_refusals_retain_every_distinct_cause_and_payload() {
        let address = VirtualAddress::new(0x0040_2000);
        assert_eq!(
            ExceptionMapping::diagnostic(&MsvcExceptionError::UnsupportedMachine {
                machine: 0x8664
            })
            .cause,
            Some(Cause::UnsupportedMachine(0x8664))
        );
        assert_eq!(
            ExceptionMapping::diagnostic(&MsvcExceptionError::Signature { magic: 0x1993_0523 })
                .cause,
            Some(Cause::Signature(0x1993_0523))
        );
        let Some(Cause::NegativeCount(count)) =
            ExceptionMapping::diagnostic(&MsvcExceptionError::NegativeCount {
                address,
                field: precision_msvc::FuncInfoCount::Catches,
                count: -7,
            })
            .cause
        else {
            panic!("count variant")
        };
        assert_eq!((count.address, count.count), (address.get(), -7));
        assert_eq!(count.field, wire::FuncInfoCount::FUNC_INFO_COUNT_CATCHES);
        let Some(Cause::StateRange(state)) =
            ExceptionMapping::diagnostic(&MsvcExceptionError::StateRange {
                address,
                state: -2,
                count: 3,
            })
            .cause
        else {
            panic!("state variant")
        };
        assert_eq!(
            (state.address, state.state, state.count),
            (address.get(), -2, 3)
        );
        let Some(Cause::UnwindOrder(order)) =
            ExceptionMapping::diagnostic(&MsvcExceptionError::UnwindOrder {
                address,
                state: 2,
                to_state: 2,
            })
            .cause
        else {
            panic!("order variant")
        };
        assert_eq!(
            (order.address, order.state, order.to_state),
            (address.get(), 2, 2)
        );
        let Some(Cause::TryRange(range)) =
            ExceptionMapping::diagnostic(&MsvcExceptionError::TryRange {
                address,
                low: 2,
                high: 1,
                catch_high: 3,
            })
            .cause
        else {
            panic!("range variant")
        };
        assert_eq!(
            (range.address, range.low, range.high, range.catch_high),
            (address.get(), 2, 1, 3)
        );
    }
}
