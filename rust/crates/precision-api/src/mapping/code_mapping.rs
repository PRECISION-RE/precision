use connectrpc::ConnectError;
use precision_contract::precision::query::v1 as wire;
use precision_operations::{CodeBlock, CodeLine, CodeReference, CodeSource};
use precision_pass_host::PassBudget;

use super::fact_metadata_mapping::FactMetadataMapping;
use super::stage_mapping::StageMapping;
use super::{AnalysisMapping, QueryMapping, resource_failure};

/// Wire projection of the lines of a code view.
#[derive(Debug)]
pub(crate) struct CodeMapping;

impl CodeMapping {
    /// One instruction with what the product knows beside it, charged to the page budget.
    ///
    /// # Errors
    ///
    /// `resource_exhausted` for a line above the memory of the request, and `internal` for tokens that cannot be
    /// encoded.
    pub(crate) fn line(
        line: &CodeLine,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::CodeLine, ConnectError> {
        budget
            .charge_storage::<wire::CodeLine>(retained(line))
            .map_err(resource_failure)?;
        Ok(wire::CodeLine {
            instruction: AnalysisMapping::instruction(&line.instruction, budget)?.into(),
            block: line.block.as_ref().map(Self::block).into(),
            names: line
                .names
                .iter()
                .map(|named| {
                    let mut name = QueryMapping::name(&named.name);
                    name.address = Some(named.address.get());
                    name
                })
                .collect(),
            comments: line
                .comments
                .iter()
                .map(|comment| wire::CodeComment {
                    text: comment.text.clone(),
                    stage: StageMapping::stage(comment.stage).into(),
                    source: FactMetadataMapping::source_class(comment.source).into(),
                    claim_id: comment.claim.to_string(),
                    address: comment.address.get(),
                    ..Default::default()
                })
                .collect(),
            references: line.references.iter().map(Self::reference).collect(),
            ..Default::default()
        })
    }

    fn block(block: &CodeBlock) -> wire::CodeBlock {
        wire::CodeBlock {
            functions: block
                .functions
                .iter()
                .map(QueryMapping::holding_function)
                .collect(),
            sources: block.sources.iter().map(Self::source).collect(),
            ..Default::default()
        }
    }

    fn source(source: &CodeSource) -> wire::CodeSource {
        wire::CodeSource {
            source: source.source.get(),
            kind: QueryMapping::reference_kind(source.kind).into(),
            support: QueryMapping::row_support(source.support).into(),
            cases: source.cases.clone(),
            ..Default::default()
        }
    }

    fn reference(reference: &CodeReference) -> wire::CodeReference {
        wire::CodeReference {
            destination: reference.destination.map(StageMapping::address).into(),
            kind: QueryMapping::reference_kind(reference.kind).into(),
            relations: QueryMapping::relations(&reference.relations),
            destination_names: QueryMapping::names(&reference.destination_names),
            import: reference.import.clone(),
            strings: reference
                .strings
                .iter()
                .map(|string| wire::CodeString {
                    encoding: QueryMapping::encoding(string.encoding).into(),
                    text: string.text.clone(),
                    ..Default::default()
                })
                .collect(),
            cases: reference.cases.clone(),
            ..Default::default()
        }
    }
}

/// Bytes the wire form of a line holds beside its own message and its instruction.
fn retained(line: &CodeLine) -> usize {
    let names = |names: &[precision_operations::FunctionName]| {
        names
            .iter()
            .map(|name| {
                size_of::<wire::FunctionName>()
                    + name.text.len()
                    + size_of_val(name.claims.as_slice())
            })
            .sum::<usize>()
    };
    let references: usize = line
        .references
        .iter()
        .map(|reference| {
            size_of::<wire::CodeReference>()
                + names(&reference.destination_names)
                + reference.import.as_ref().map_or(0, String::len)
                + reference
                    .strings
                    .iter()
                    .map(|string| size_of::<wire::CodeString>() + string.text.len())
                    .sum::<usize>()
                + reference.relations.len() * size_of::<wire::RelationSupport>()
                + size_of_val(reference.cases.as_slice())
        })
        .sum();
    let comments: usize = line
        .comments
        .iter()
        .map(|comment| size_of::<wire::CodeComment>() + comment.text.len())
        .sum();
    let block = line.block.as_ref().map_or(0, |block| {
        block.functions.len() * size_of::<wire::ContainingFunction>()
            + block.sources.len() * size_of::<wire::CodeSource>()
    });
    let own_names: usize = line
        .names
        .iter()
        .map(|named| {
            size_of::<wire::FunctionName>()
                + named.name.text.len()
                + size_of_val(named.name.claims.as_slice())
        })
        .sum();
    own_names + comments + references + block
}
