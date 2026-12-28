use std::{convert::Infallible, ops::ControlFlow};

use precision_attribution::TrackedAttribution;
use precision_binary_model::{InputIdentity, SHA256_HEX_CHARS, VirtualAddress};
use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};
use precision_decimal_integer::with_decimal_text;
use precision_project_format::{HashSink, write_canonical_json_character};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use crate::{DerivedError, JournalError};

type Progress = Result<ControlFlow<()>, JournalError>;
const DECIMAL_TEXT_BYTES: usize = i128::MAX.ilog10() as usize + 2;

/// Streams the canonical selection with one borrowed frame for the active scalar.
pub(super) fn emit<'resources, A>(
    selected: &SelectedAnalysisSet,
    sink: &mut HashSink,
    memory: &ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Progress
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    emit_selection(selected, Some(sink), memory, Some(checkpoint), frame)
}

pub(super) fn verify<'resources, A>(
    selected: &SelectedAnalysisSet,
    memory: &ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Progress
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    emit_selection(selected, None, memory, Some(checkpoint), frame)
}

pub(super) fn emit_prepared<'resources, A>(
    selected: &SelectedAnalysisSet,
    sink: &mut HashSink,
    memory: &ScopedMemory<'resources, A>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Progress
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    emit_selection(selected, Some(sink), memory, None, frame)
}

fn emit_selection<'resources, A>(
    selected: &SelectedAnalysisSet,
    sink: Option<&mut HashSink>,
    memory: &ScopedMemory<'resources, A>,
    checkpoint: Option<&dyn Fn() -> Result<(), JournalError>>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Progress
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    type Selections<'a> = std::slice::Iter<'a, SelectedAnalysis>;
    type Addresses<'a> = std::iter::Enumerate<std::slice::Iter<'a, VirtualAddress>>;

    if let Some(checkpoint) = checkpoint
        && crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let scalar = SHA256_HEX_CHARS
        .max(DECIMAL_TEXT_BYTES + size_of::<Addresses<'_>>())
        .max(size_of::<std::str::Chars<'_>>() + char::MAX.len_utf8());
    let bytes = (size_of::<SelectionWriter<'_, '_, A>>()
        + size_of::<SelectionWorkspace<'_, '_, '_, A>>()
        + size_of::<(Selections<'_>, &SelectedAnalysis)>()
        + scalar) as u64;
    let scratch = frame
        .grow(bytes)
        .map(|()| SelectionWorkspace { frame, bytes });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _scratch = scratch.map_err(Into::<DerivedError>::into)?;
    let mut writer = SelectionWriter {
        sink,
        memory,
        checkpoint,
    };
    if writer.literal(b"[")?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut selections = selected.selections().iter();
    if let Some(first) = selections.next()
        && writer.selection(first)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    for item in selections {
        if writer.literal(b",")?.is_break() || writer.selection(item)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    if writer.literal(b"]")?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match checkpoint {
        Some(checkpoint) => crate::derived::checked_checkpoint(&mut || checkpoint()),
        None => Ok(ControlFlow::Continue(())),
    }
}

struct SelectionWorkspace<'scope, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    frame: &'scope mut MemoryReservation<'memory, 'resources, A>,
    bytes: u64,
}

impl<A: ResourceAdmission + ?Sized> Drop for SelectionWorkspace<'_, '_, '_, A> {
    fn drop(&mut self) {
        let released = self.frame.shrink(self.bytes);
        debug_assert!(released);
    }
}

struct SelectionWriter<'scope, 'resources, A: ResourceAdmission + ?Sized> {
    sink: Option<&'scope mut HashSink>,
    memory: &'scope ScopedMemory<'resources, A>,
    checkpoint: Option<&'scope dyn Fn() -> Result<(), JournalError>>,
}

impl<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized> SelectionWriter<'_, '_, A> {
    fn selection(&mut self, item: &SelectedAnalysis) -> Progress {
        let request = &item.request;
        if self.literal(b"{\"namespace\":")?.is_break()
            || self.identity(item.namespace.identity_ref())?.is_break()
            || self
                .literal(b",\"request\":{\"additional_entries\":[")?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        for (index, address) in request.additional_entries.iter().enumerate() {
            if index != 0 && self.literal(b",")?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if with_decimal_text(address.get(), |text| self.quoted_scalar(text))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        if self.literal(b"],\"input\":")?.is_break()
            || self.identity(&request.input)?.is_break()
            || self.literal(b",\"minimum_string_characters\":")?.is_break()
            || with_decimal_text(request.minimum_string_characters, |digits| {
                self.literal(digits.as_bytes())
            })?
            .is_break()
            || self.literal(b",\"producer\":{\"name\":")?.is_break()
            || self.text(request.producer.name().as_str())?.is_break()
            || self.literal(b",\"version\":")?.is_break()
            || self.text(request.producer.version().as_str())?.is_break()
            || self.literal(b"}},\"selected_by\":")?.is_break()
            || self.attribution(&item.selected_by)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        self.literal(b"}")
    }

    fn attribution(&mut self, attribution: &TrackedAttribution) -> Progress {
        match attribution {
            TrackedAttribution::Minimal(value) => {
                if self.literal(b"{\"client\":")?.is_break()
                    || self.text(value.client().as_str())?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                self.literal(b",\"level\":\"minimal\"}")
            }
            TrackedAttribution::Reduced(value) => {
                if self.literal(b"{\"client\":")?.is_break()
                    || self.text(value.client().as_str())?.is_break()
                    || self.literal(b",\"decision_origin\":")?.is_break()
                    || self
                        .quoted_scalar(value.decision_origin().name())?
                        .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                self.literal(b",\"level\":\"reduced\"}")
            }
            TrackedAttribution::Complete(value) => {
                if self.literal(b"{\"author\":")?.is_break()
                    || self.text(value.author().as_str())?.is_break()
                    || self.literal(b",\"client\":")?.is_break()
                    || self.text(value.client().as_str())?.is_break()
                    || self.literal(b",\"level\":\"complete\"")?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                if let Some(llm) = value.llm() {
                    if self.literal(b",\"llm\":{\"decision_origin\":")?.is_break()
                        || self.quoted_scalar(llm.decision_origin().name())?.is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    if let Some(model) = llm.model()
                        && (self.literal(b",\"model\":")?.is_break()
                            || self.text(model.as_str())?.is_break())
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    if self.literal(b"}")?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                self.literal(b"}")
            }
        }
    }

    fn identity(&mut self, identity: &InputIdentity) -> Progress {
        identity.with_hexadecimal_text(|text| self.quoted_scalar(text))
    }

    fn quoted_scalar(&mut self, text: &str) -> Progress {
        if self.literal(b"\"")?.is_break() || self.literal(text.as_bytes())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        self.literal(b"\"")
    }

    fn text(&mut self, text: &str) -> Progress {
        if self.literal(b"\"")?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        for character in text.chars() {
            if self.ready()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            match write_canonical_json_character(character, |bytes| {
                if let Some(sink) = &mut self.sink {
                    sink.update(bytes);
                }
                Ok::<(), Infallible>(())
            }) {
                Ok(()) => {}
                Err(never) => match never {},
            }
        }
        self.literal(b"\"")
    }

    fn ready(&self) -> Progress {
        if let Some(checkpoint) = self.checkpoint
            && (crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break()
                || crate::derived::storage::stored_hash_checkpoint(self.memory)?.is_break())
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(()))
    }

    fn literal(&mut self, bytes: &[u8]) -> Progress {
        if self.ready()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(sink) = &mut self.sink {
            sink.update(bytes);
        }
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_attribution::{
        AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
        TrackingLevel,
    };
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::NamespaceId;
    use precision_project_format::encode_identity;
    use precision_resource_bounds::{
        DiagnosticContinuation, DiagnosticReservations, LiveMemoryReservation, ResourceBound,
        ResourceBoundError, ResourceBounds,
    };

    struct StoppedSource(ResourceBounds);

    impl ResourceAdmission for StoppedSource {
        type Error = ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.0.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            self.0.checked_total(bound, current, additional)
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            grant: &mut Option<LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, grant)
        }

        fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
            Some(Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 3,
                attempted: 4,
            }))
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }
    }

    #[test]
    fn the_empty_selection_stops_at_the_source_checkpoint_before_emission() {
        let admission = StoppedSource(ResourceBounds::default());
        let memory = ScopedMemory::new(&admission);
        let mut frame = memory.reserve(0).unwrap();
        let mut output = HashSink::new();
        assert!(matches!(
            emit(
                &SelectedAnalysisSet::default(),
                &mut output,
                &memory,
                &|| Ok(()),
                &mut frame
            ),
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 3,
                    attempted: 4
                }
            )))
        ));
        assert_eq!(output.finish(), InputIdentity::of_content(b""));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn selection_stream_matches_canonical_bytes_for_all_attributions() {
        let recipe = crate::derived::all_kinds_candidate().recipe;
        let record = AttributionRecord::builder()
            .client(ClientName::new("review-é").unwrap())
            .author(AuthorName::new("Alice \\\"é").unwrap())
            .build();
        let declared = AttributionRecord::builder()
            .client(record.client().clone())
            .author(record.author().clone())
            .llm(LlmParticipation::new(
                Some(ModelName::new("model-é").unwrap()),
                DecisionOrigin::Llm,
            ))
            .build();
        let undeclared = AttributionRecord::builder()
            .client(record.client().clone())
            .author(record.author().clone())
            .llm(LlmParticipation::new(None, DecisionOrigin::Human))
            .build();
        let selections = [record, declared, undeclared]
            .iter()
            .flat_map(|record| {
                TrackingLevel::ALL
                    .into_iter()
                    .map(move |level| (record, level))
            })
            .enumerate()
            .map(|(index, (record, level))| {
                let mut request = recipe.request.clone();
                request.additional_entries =
                    vec![VirtualAddress::new(0), VirtualAddress::new(u64::MAX)];
                request.minimum_string_characters = u32::MAX;
                SelectedAnalysis::builder()
                    .namespace(NamespaceId::new(InputIdentity::of_content(&[
                        u8::try_from(index).unwrap(),
                    ])))
                    .request(request)
                    .selected_by(level.project(record))
                    .build()
            })
            .collect();
        let selected = SelectedAnalysisSet::new(selections).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(256).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(17).unwrap();
        let mut frame = memory.reserve(0).unwrap();
        for selections in [SelectedAnalysisSet::default(), selected] {
            let mut actual = HashSink::new();
            assert!(
                emit(&selections, &mut actual, &memory, &|| Ok(()), &mut frame)
                    .unwrap()
                    .is_continue()
            );
            assert_eq!(
                actual.finish(),
                InputIdentity::of_content(&encode_identity(&selections).unwrap())
            );
            assert_eq!(memory.retained_bytes(), 17);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
