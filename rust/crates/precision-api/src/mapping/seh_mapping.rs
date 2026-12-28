use precision_binary_model::VirtualAddress;
use precision_contract::precision::analysis::v1 as wire;
use precision_msvc::{
    Seh4Function, Seh4Registration, SehHandlerCall, SehMetadataDiagnostic, SehScopeError,
    SehStateWrite,
};

/// SEH4 scope hypotheses and separate structured refusals without ABI promotion.
#[derive(Debug)]
pub(super) struct SehMapping;

#[cfg(test)]
mod tests;

impl SehMapping {
    pub(super) fn function(function: &Seh4Function) -> wire::StaticSeh4Function {
        let table = &function.table;
        wire::StaticSeh4Function {
            registration: Some(Self::registration(function.registration)).into(),
            table: Some(wire::StaticSeh4ScopeTable {
                descriptor: table.descriptor.get(),
                cookies: Some(wire::StaticSeh4CookieOffsets {
                    gs_cookie: table.cookies.gs_cookie,
                    gs_cookie_xor: table.cookies.gs_cookie_xor,
                    eh_cookie: table.cookies.eh_cookie,
                    eh_cookie_xor: table.cookies.eh_cookie_xor,
                    ..Default::default()
                })
                .into(),
                observed_states: table.observed_states.clone(),
                records: table
                    .records
                    .iter()
                    .map(|record| wire::StaticSehScopeRecord {
                        index: record.index,
                        enclosing_level: record.enclosing_level,
                        filter: record.filter.map(VirtualAddress::get),
                        handler: record.handler.map(VirtualAddress::get),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })
            .into(),
            state_writes: function
                .state_writes
                .iter()
                .map(Self::state_write)
                .collect(),
            handler_calls: function
                .handler_calls
                .iter()
                .map(Self::handler_call)
                .collect(),
            ..Default::default()
        }
    }

    pub(super) fn registration(registration: Seh4Registration) -> wire::StaticSeh4Registration {
        wire::StaticSeh4Registration {
            entry: registration.entry.get(),
            descriptor: registration.descriptor.get(),
            handler: registration.handler.get(),
            instruction: registration.instruction.get(),
            try_level_displacement: registration.try_level_displacement,
            helper: registration.helper.map(Self::helper).into(),
            ..Default::default()
        }
    }

    fn helper(
        helper: precision_msvc::Seh4RegistrationHelper,
    ) -> wire::StaticSeh4RegistrationHelper {
        wire::StaticSeh4RegistrationHelper {
            entry: helper.entry.get(),
            registration_instruction: helper.registration_instruction.get(),
            stack_allocation_bytes: helper.stack_allocation_bytes,
            security_cookie: helper.security_cookie.get(),
            stores_gs_cookie: helper.stores_gs_cookie,
            ..Default::default()
        }
    }

    fn state_write(write: &SehStateWrite) -> wire::StaticSehStateWrite {
        wire::StaticSehStateWrite {
            instruction: write.instruction.get(),
            state: write.state,
            ..Default::default()
        }
    }

    fn handler_call(call: &SehHandlerCall) -> wire::StaticSehHandlerCall {
        wire::StaticSehHandlerCall {
            instruction: call.instruction.get(),
            import_slot: call.import_slot.get(),
            ..Default::default()
        }
    }

    pub(super) fn diagnostic(diagnostic: &SehMetadataDiagnostic) -> wire::StaticSehDiagnostic {
        use wire::__buffa::oneof::static_seh_failure::Cause;
        let cause = match &diagnostic.cause {
            SehScopeError::UnsupportedMachine { machine } => {
                Cause::UnsupportedMachine(u32::from(*machine))
            }
            SehScopeError::RecordAddressOverflow { descriptor, index } => {
                Cause::from(wire::StaticSehRecordAddressOverflow {
                    descriptor: descriptor.get(),
                    index: *index,
                    ..Default::default()
                })
            }
            SehScopeError::InvalidEnclosingLevel {
                descriptor,
                index,
                level,
            } => Cause::from(wire::StaticSehInvalidEnclosingLevel {
                descriptor: descriptor.get(),
                index: *index,
                level: *level,
                ..Default::default()
            }),
            SehScopeError::EnclosingOrder {
                descriptor,
                index,
                enclosing,
            } => Cause::from(wire::StaticSehEnclosingOrder {
                descriptor: descriptor.get(),
                index: *index,
                enclosing: *enclosing,
                ..Default::default()
            }),
            SehScopeError::Mapping(error) => {
                Cause::from(super::msvc_failure_mapping::MsvcFailureMapping::of(
                    diagnostic.registration.descriptor,
                    error,
                ))
            }
            SehScopeError::InvalidTryLevel { instruction, level } => {
                Cause::from(wire::StaticSehInvalidTryLevel {
                    instruction: instruction.get(),
                    level: *level,
                    ..Default::default()
                })
            }
        };
        wire::StaticSehDiagnostic {
            registration: Some(Self::registration(diagnostic.registration)).into(),
            state_writes: diagnostic
                .state_writes
                .iter()
                .map(Self::state_write)
                .collect(),
            handler_calls: diagnostic
                .handler_calls
                .iter()
                .map(Self::handler_call)
                .collect(),
            failure: Some(wire::StaticSehFailure {
                cause: Some(cause),
                ..Default::default()
            })
            .into(),
            ..Default::default()
        }
    }
}
