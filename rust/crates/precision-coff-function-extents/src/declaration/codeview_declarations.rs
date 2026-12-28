use object::SectionIndex;
use precision_codeview_coff::{CodeViewCoffReadError, CodeViewCoffSection, DEBUG_S_SECTION_NAME};
use precision_coff::{CoffMaterial, CoffReadError};
use precision_pass_host::PassBudget;

use super::{CoffDeclarationSource, CoffFunctionDeclaration};
use crate::CoffExtentError;
use crate::error::CoffCodeViewRefusal;

/// Procedure declarations of every `CodeView` symbol section, plus the refusals that keep their own outcome.
pub(crate) struct CodeViewDeclarations {
    /// Declared roots, one per located procedure record.
    pub(crate) declarations: Vec<CoffFunctionDeclaration>,
    /// Refusals of sections and procedures, each kept with its section.
    pub(crate) refusals: Vec<CoffCodeViewRefusal>,
}

/// Reads the located procedures of every `.debug$S` section of the object.
pub(crate) fn read_codeview_declarations(
    material: &CoffMaterial<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<CodeViewDeclarations, CoffExtentError> {
    let mut found = CodeViewDeclarations {
        declarations: Vec::new(),
        refusals: Vec::new(),
    };
    let count = material.section_headers().map_or(0, <[_]>::len);
    for index in 1..=count {
        let section_index = SectionIndex(index);
        let Some(section) = material.section(section_index, budget)? else {
            continue;
        };
        if section.name != DEBUG_S_SECTION_NAME {
            continue;
        }
        match CodeViewCoffSection::parse(material, section_index, budget) {
            Ok(Some(codeview)) => collect_section(codeview, section_index, &mut found)?,
            Ok(None) => {}
            Err(source) => found.refusals.push(CoffCodeViewRefusal::Section {
                section: section_index,
                source: record_failure(source)?,
            }),
        }
    }
    Ok(found)
}

/// Appends the located procedures of one parsed symbol section, keeping every refusal with its own source.
fn collect_section(
    codeview: CodeViewCoffSection<'_, '_>,
    section_index: SectionIndex,
    found: &mut CodeViewDeclarations,
) -> Result<(), CoffExtentError> {
    for stream in codeview.into_streams() {
        for outcome in stream.into_procedures() {
            let procedure = match outcome.into_procedure() {
                Ok(procedure) => procedure,
                Err(source) => {
                    found.refusals.push(CoffCodeViewRefusal::Procedure {
                        section: section_index,
                        source: record_failure(source)?,
                    });
                    continue;
                }
            };
            let length = u64::from(procedure.original().fixed().proc_len.get());
            match procedure.into_location() {
                Ok(location) => match location.into_code() {
                    Ok(span) => found.declarations.push(CoffFunctionDeclaration {
                        section: span.section().index,
                        entry: span.section_offset(),
                        symbol: None,
                        length: Some(length),
                        source: CoffDeclarationSource::CodeView,
                    }),
                    Err(source) => {
                        found
                            .refusals
                            .push(code_refusal(section_index, record_failure(source)?));
                    }
                },
                Err(source) => found.refusals.push(CoffCodeViewRefusal::Location {
                    section: section_index,
                    source: record_failure(source)?,
                }),
            }
        }
    }
    Ok(())
}

/// Keeps the failure of one `CodeView` record as its refusal, and turns a budget stop into the stop of the material.
///
/// A stop is not a refusal of one record: the material stops with the typed source, never with a refused section.
fn record_failure(source: CodeViewCoffReadError) -> Result<CodeViewCoffReadError, CoffExtentError> {
    match source {
        CodeViewCoffReadError::Stopped(stop)
        | CodeViewCoffReadError::Coff(CoffReadError::Stopped(stop)) => {
            Err(CoffReadError::from(stop).into())
        }
        other => Ok(other),
    }
}

/// The refusal of a procedure's code span: an undefined target is its own outcome.
fn code_refusal(section: SectionIndex, source: CodeViewCoffReadError) -> CoffCodeViewRefusal {
    match source {
        CodeViewCoffReadError::UndefinedSymbol { .. } => {
            CoffCodeViewRefusal::UndefinedTarget { section, source }
        }
        source => CoffCodeViewRefusal::Location { section, source },
    }
}

#[cfg(test)]
mod tests {
    use object::SectionIndex;
    use precision_codeview_coff::CodeViewCoffReadError;
    use precision_coff::CoffReadError;
    use precision_pass_host::PassStop;

    use super::record_failure;
    use crate::CoffExtentError;

    #[test]
    fn a_budget_stop_of_the_code_view_read_stops_the_material() {
        assert!(matches!(
            record_failure(CodeViewCoffReadError::Stopped(PassStop::DeadlineReached)),
            Err(CoffExtentError::Source(CoffReadError::Stopped(
                PassStop::DeadlineReached
            )))
        ));
    }

    #[test]
    fn a_budget_stop_of_the_coff_read_stops_the_material() {
        assert!(matches!(
            record_failure(CodeViewCoffReadError::Coff(CoffReadError::Stopped(
                PassStop::DeadlineReached
            ))),
            Err(CoffExtentError::Source(CoffReadError::Stopped(
                PassStop::DeadlineReached
            )))
        ));
    }

    #[test]
    fn a_record_failure_stays_the_refusal_of_its_record() {
        let source = CodeViewCoffReadError::SectionKind {
            section: SectionIndex(2),
        };
        assert!(matches!(
            record_failure(source),
            Ok(CodeViewCoffReadError::SectionKind { .. })
        ));
    }
}
