use bon::Builder;
use precision_binary_model::FileOffset;
use precision_pass_host::PassBudget;
use std::collections::BTreeMap;

use super::{CodeViewScopeOutcome, CodeViewSequentialScope, scope_kind};
use crate::{CodeViewScopeReadError, CodeViewSymbol};

/// Positional sequential scope relations with all unmatched ends retained.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewScopeIndex<'data> {
    scopes: BTreeMap<FileOffset, CodeViewScopeOutcome<'data>>,
    diagnostics: Vec<CodeViewScopeReadError>,
}

impl<'data> CodeViewScopeIndex<'data> {
    /// Interpret one supplied symbol stream without reading or qualifying raw link fields.
    ///
    /// # Errors
    /// Nonincreasing record positions or original cumulative pass refusal.
    pub fn parse(
        records: &[CodeViewSymbol<'data>],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CodeViewScopeReadError> {
        budget.charge::<Self>(0)?;
        let mut scopes = BTreeMap::new();
        let mut diagnostics = Vec::new();
        let mut stack: Vec<CodeViewSymbol<'data>> = Vec::new();
        let mut previous = None;
        for &record in records {
            budget.checkpoint()?;
            if let Some(previous) = previous
                && record.offset <= previous
            {
                return Err(CodeViewScopeReadError::RecordOrder {
                    previous,
                    offset: record.offset,
                });
            }
            previous = Some(record.offset);
            if scope_kind::starts_scope(record.kind) {
                budget.charge_storage::<CodeViewSymbol<'data>>(0)?;
                stack.push(record);
            }
            if record.kind.ends_scope() {
                if let Some(begin) = stack.pop() {
                    let sequential_scope = if scope_kind::compatible_end(begin.kind, record.kind) {
                        Ok(CodeViewSequentialScope::builder()
                            .begin(begin)
                            .end(record)
                            .maybe_parent(stack.last().copied())
                            .build())
                    } else {
                        Err(CodeViewScopeReadError::EndKind {
                            begin: begin.offset,
                            begin_kind: begin.kind,
                            end: record.offset,
                            end_kind: record.kind,
                        })
                    };
                    budget.charge::<CodeViewScopeOutcome<'data>>(0)?;
                    scopes.insert(
                        begin.offset,
                        CodeViewScopeOutcome::builder()
                            .begin(begin)
                            .sequential_scope(sequential_scope)
                            .build(),
                    );
                } else {
                    budget.charge::<CodeViewScopeReadError>(0)?;
                    diagnostics.push(CodeViewScopeReadError::UnexpectedEnd {
                        offset: record.offset,
                        kind: record.kind,
                    });
                }
            }
        }
        for begin in stack {
            budget.charge::<CodeViewScopeOutcome<'data>>(0)?;
            scopes.insert(
                begin.offset,
                CodeViewScopeOutcome::builder()
                    .begin(begin)
                    .sequential_scope(Err(CodeViewScopeReadError::Unclosed {
                        offset: begin.offset,
                        kind: begin.kind,
                    }))
                    .build(),
            );
        }
        Ok(Self::builder()
            .scopes(scopes)
            .diagnostics(diagnostics)
            .build())
    }

    /// Retained outcome for the actual original opening-record position.
    pub fn scope(&self, begin: FileOffset) -> Option<&CodeViewScopeOutcome<'data>> {
        self.scopes.get(&begin)
    }

    /// Every retained scope outcome in original opening-position order.
    pub fn scopes(&self) -> impl Iterator<Item = &CodeViewScopeOutcome<'data>> {
        self.scopes.values()
    }

    /// Original closing records without an opening record.
    pub fn diagnostics(&self) -> &[CodeViewScopeReadError] {
        &self.diagnostics
    }
}
