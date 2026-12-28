use precision_contract::precision::analysis::v1 as wire;
use precision_pass_host::PassStop;

use super::error::NativeEncodingWorkError;

mod measurement;

/// Generated report messages, result envelopes and scalar text of one codec traversal.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReportEncodingWork {
    pub(super) message_slots: usize,
    pub(super) json_scalar_bytes: usize,
    pub(super) scalar_values: usize,
}

impl ReportEncodingWork {
    pub(super) const FAILURE_STORAGE_BYTES: usize =
        crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
            NativeEncodingWorkError,
        >();

    /// Adds disjoint generated-message and scalar work without replaying either payload.
    pub(super) fn include(&mut self, additional: Self) -> Result<(), NativeEncodingWorkError> {
        let message_slots = self
            .message_slots
            .checked_add(additional.message_slots)
            .filter(|count| u32::try_from(*count).is_ok())
            .ok_or(NativeEncodingWorkError::MessageSlots {
                current: self.message_slots,
            })?;
        let json_scalar_bytes = self
            .json_scalar_bytes
            .checked_add(additional.json_scalar_bytes)
            .ok_or(NativeEncodingWorkError::ScalarBytes {
                current: self.json_scalar_bytes,
                additional: additional.json_scalar_bytes,
            })?;
        let scalar_values = self
            .scalar_values
            .checked_add(additional.scalar_values)
            .ok_or(NativeEncodingWorkError::ScalarValues {
                current: self.scalar_values,
                additional: additional.scalar_values,
            })?;
        self.scalar_values = scalar_values;
        self.message_slots = message_slots;
        self.json_scalar_bytes = json_scalar_bytes;
        Ok(())
    }

    /// Removes a previously included disjoint component before replacing its alternative.
    pub(super) fn without(self, previous: Self) -> Option<Self> {
        Some(Self {
            message_slots: self.message_slots.checked_sub(previous.message_slots)?,
            json_scalar_bytes: self
                .json_scalar_bytes
                .checked_sub(previous.json_scalar_bytes)?,
            scalar_values: self.scalar_values.checked_sub(previous.scalar_values)?,
        })
    }

    /// Componentwise capacity for mutually exclusive generated alternatives.
    pub(super) fn maximum(self, alternative: Self) -> Self {
        Self {
            message_slots: self.message_slots.max(alternative.message_slots),
            json_scalar_bytes: self.json_scalar_bytes.max(alternative.json_scalar_bytes),
            scalar_values: self.scalar_values.max(alternative.scalar_values),
        }
    }

    pub(super) fn of(
        report: &wire::AnalyzeStaticResponse,
        mut checkpoint: impl FnMut() -> Result<(), PassStop>,
    ) -> Result<Self, NativeEncodingWorkError> {
        checkpoint()?;
        let mut work = Self::default();
        report.accumulate(&mut work, &mut checkpoint)?;
        Ok(work)
    }

    fn message<T: MessageWork>(
        &mut self,
        message: &T,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        self.message_slot(checkpoint)?;
        message.accumulate(self, checkpoint)
    }

    pub(super) fn message_slot(
        &mut self,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        checkpoint()?;
        self.message_slots = self
            .message_slots
            .checked_add(1)
            .filter(|count| u32::try_from(*count).is_ok())
            .ok_or(NativeEncodingWorkError::MessageSlots {
                current: self.message_slots,
            })?;
        Ok(())
    }

    pub(super) fn unsigned(
        &mut self,
        value: u64,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        checkpoint()?;
        let bytes = value.checked_ilog10().unwrap_or(0) as usize + 1;
        let json_scalar_bytes = self.json_scalar_bytes.checked_add(bytes).ok_or(
            NativeEncodingWorkError::ScalarBytes {
                current: self.json_scalar_bytes,
                additional: bytes,
            },
        )?;
        let scalar_values =
            self.scalar_values
                .checked_add(1)
                .ok_or(NativeEncodingWorkError::ScalarValues {
                    current: self.scalar_values,
                    additional: 1,
                })?;
        self.json_scalar_bytes = json_scalar_bytes;
        self.scalar_values = scalar_values;
        Ok(())
    }
}

trait MessageWork {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError>;
}

macro_rules! message_work {
    ($type:ident; unsigned[$($unsigned:ident),*]; optional[$($optional:ident),*]; repeated[$($repeated:ident),*]; messages[$($message:ident),*]; lists[$($list:ident),*]) => {
        impl MessageWork for wire::$type {
            fn accumulate(&self, work: &mut ReportEncodingWork, checkpoint: &mut dyn FnMut() -> Result<(), PassStop>) -> Result<(), NativeEncodingWorkError> {
                $(if self.$unsigned != 0 { work.unsigned(self.$unsigned, checkpoint)?; })*
                $(if let Some(value) = self.$optional { work.unsigned(value, checkpoint)?; })*
                $(for value in &self.$repeated { work.unsigned(*value, checkpoint)?; })*
                $(if self.$message.is_set() { work.message(&*self.$message, checkpoint)?; })*
                $(for message in &self.$list { work.message(message, checkpoint)?; })*
                let _ = (work, checkpoint);
                Ok(())
            }
        }
    };
}

message_work!(AnalyzeStaticResponse; unsigned[refused_string_count]; optional[]; repeated[];
    messages[call_graph, summary]; lists[functions, references, diagnostics, data_references, strings,
    jump_tables, classes, virtual_tables, metadata_diagnostics, exception_functions,
    seh_functions, seh_diagnostics, seh_registrations]);
message_work!(StaticAnalysisSummary; unsigned[function_count, reference_count, data_reference_count,
    string_count, jump_table_count, class_count, virtual_table_count, exception_function_count, diagnostic_count,
    refused_string_count];
    optional[]; repeated[]; messages[cache, stored_report]; lists[]);
message_work!(StaticReportCitation; unsigned[]; optional[]; repeated[]; messages[]; lists[]);
message_work!(NativePublishedReport; unsigned[]; optional[]; repeated[]; messages[outcome]; lists[]);
message_work!(NativeCacheWriteOutcome; unsigned[]; optional[]; repeated[]; messages[]; lists[]);
message_work!(NativeUncachedReport; unsigned[]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSeedEvidence; unsigned[]; optional[source]; repeated[]; messages[]; lists[]);
message_work!(TransferResolution; unsigned[address]; optional[]; repeated[jump_addresses]; messages[]; lists[]);
message_work!(FlowEdge; unsigned[source]; optional[target, pointer_slot]; repeated[]; messages[resolution]; lists[]);
message_work!(StaticBasicBlock; unsigned[start, end_exclusive]; optional[]; repeated[]; messages[]; lists[successors]);
message_work!(StaticFunctionCandidate; unsigned[entry]; optional[]; repeated[]; messages[thunk]; lists[evidence, blocks]);
message_work!(StaticAnalysisDiagnostic; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticCallGraphEdge; unsigned[caller]; optional[callee]; repeated[]; messages[transfer]; lists[]);
message_work!(StaticCallGraph; unsigned[]; optional[]; repeated[functions]; messages[]; lists[edges]);
message_work!(StaticDataReference; unsigned[source, target]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticStringCandidate; unsigned[address]; optional[]; repeated[]; messages[]; lists[references]);
message_work!(StaticJumpTable; unsigned[dispatch]; optional[comparison, guard, default_target, mask, index_table]; repeated[]; messages[]; lists[entries]);
message_work!(StaticJumpTableEntry; unsigned[slot, target]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticRttiClass; unsigned[type_descriptor, hierarchy]; optional[]; repeated[]; messages[]; lists[bases]);
message_work!(StaticRttiBase; unsigned[descriptor, type_descriptor]; optional[class_hierarchy]; repeated[]; messages[displacement]; lists[]);
message_work!(StaticMemberDisplacement; unsigned[]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticVirtualTable; unsigned[address]; optional[]; repeated[]; messages[rtti, boundary]; lists[methods, object_writes]);
message_work!(StaticRttiVirtualTable; unsigned[locator, type_descriptor]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticVirtualMethod; unsigned[slot, target]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticObjectVirtualPointerWrite; unsigned[instruction]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionFunction; unsigned[descriptor]; optional[unwind_map, try_map, ip_map]; repeated[]; messages[specification]; lists[unwind, tries, registrations]);
message_work!(StaticExceptionUnwind; unsigned[descriptor]; optional[action]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionTry; unsigned[descriptor, handler_array]; optional[]; repeated[]; messages[]; lists[catches]);
message_work!(StaticExceptionCatch; unsigned[descriptor]; optional[type_descriptor, handler]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionSpecification; unsigned[descriptor, type_array]; optional[]; repeated[]; messages[]; lists[types]);
message_work!(StaticExceptionRegistration; unsigned[instruction, handler]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSeh4Function; unsigned[]; optional[]; repeated[]; messages[registration, table]; lists[state_writes, handler_calls]);
message_work!(StaticSeh4Registration; unsigned[entry, descriptor, handler, instruction]; optional[]; repeated[]; messages[helper]; lists[]);
message_work!(StaticSeh4RegistrationHelper; unsigned[entry, registration_instruction, security_cookie]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSeh4ScopeTable; unsigned[descriptor]; optional[]; repeated[]; messages[cookies]; lists[records]);
message_work!(StaticSeh4CookieOffsets; unsigned[]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehScopeRecord; unsigned[]; optional[filter, handler]; repeated[]; messages[]; lists[]);
message_work!(StaticSehStateWrite; unsigned[instruction]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehHandlerCall; unsigned[instruction, import_slot]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehDiagnostic; unsigned[]; optional[]; repeated[]; messages[registration, failure]; lists[state_writes, handler_calls]);
message_work!(StaticSehRecordAddressOverflow; unsigned[descriptor]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehInvalidEnclosingLevel; unsigned[descriptor]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehEnclosingOrder; unsigned[descriptor]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticSehInvalidTryLevel; unsigned[instruction]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcUnmapped; unsigned[address, byte_count]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcHierarchyRange; unsigned[base_end_index, parent_end_index]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcRootMismatch; unsigned[expected_address, actual_address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcUnterminatedName; unsigned[address, maximum_bytes]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcNameEncoding; unsigned[address, valid_up_to]; optional[error_length]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcNameValue; unsigned[address]; optional[maximum_bytes, actual_bytes]; repeated[]; messages[]; lists[]);
message_work!(StaticMsvcDeclaredStructureSize; unsigned[address, limit_bytes, attempted_bytes]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionNegativeCount; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionStateRange; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionUnwindOrder; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionTryRange; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);
message_work!(StaticExceptionUnlinked; unsigned[address]; optional[]; repeated[]; messages[]; lists[]);

impl MessageWork for wire::StaticVirtualTableBoundary {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        use wire::static_virtual_table_boundary::Kind;
        if self.slot != 0 {
            work.unsigned(self.slot, checkpoint)?;
        }
        match self.kind {
            Some(Kind::NonCodePointer(value)) => work.unsigned(value, checkpoint)?,
            Some(Kind::MappingEnd(_) | Kind::FollowingLocator(_) | Kind::FollowingTable(_))
            | None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

impl MessageWork for wire::NativeReportCacheOutcome {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        use wire::native_report_cache_outcome::Outcome;
        match &self.outcome {
            Some(Outcome::Published(value)) => work.message(&**value, checkpoint)?,
            Some(Outcome::Uncached(value)) => work.message(&**value, checkpoint)?,
            Some(Outcome::Hit(_)) | None => {}
        }
        Ok(())
    }
}

impl MessageWork for wire::StaticSehFailure {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        use wire::static_seh_failure::Cause;
        match &self.cause {
            Some(Cause::UnsupportedMachine(_)) | None => {}
            Some(Cause::RecordAddressOverflow(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::InvalidEnclosingLevel(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::EnclosingOrder(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::Mapping(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::InvalidTryLevel(value)) => work.message(&**value, checkpoint)?,
        }
        Ok(())
    }
}

impl MessageWork for wire::StaticMsvcDiagnostic {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        use wire::static_msvc_diagnostic::Cause;
        if self.address != 0 {
            work.unsigned(self.address, checkpoint)?;
        }
        match &self.cause {
            Some(
                Cause::LocatorSignature(_)
                | Cause::HierarchySignature(_)
                | Cause::EmptyHierarchy(_),
            )
            | None => {}
            Some(Cause::TypeDecoration(value) | Cause::MissingBaseHierarchy(value)) => {
                work.unsigned(*value, checkpoint)?;
            }
            Some(Cause::Unmapped(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::HierarchyRange(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::RootMismatch(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::UnterminatedName(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::NameEncoding(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::NameValue(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::Exception(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::DeclaredStructureSize(value)) => work.message(&**value, checkpoint)?,
        }
        Ok(())
    }
}

impl MessageWork for wire::StaticMsvcExceptionDiagnostic {
    fn accumulate(
        &self,
        work: &mut ReportEncodingWork,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<(), NativeEncodingWorkError> {
        use wire::static_msvc_exception_diagnostic::Cause;
        match &self.cause {
            Some(Cause::UnsupportedMachine(_) | Cause::Signature(_)) | None => {}
            Some(Cause::NegativeCount(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::StateRange(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::UnwindOrder(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::TryRange(value)) => work.message(&**value, checkpoint)?,
            Some(Cause::Unlinked(value)) => work.message(&**value, checkpoint)?,
        }
        Ok(())
    }
}
