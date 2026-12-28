use precision_contract::precision::analysis::v1::StaticStringEncoding;
use precision_contract::precision::annotation::v1::{
    CrossReferenceKind, ReturnBehavior, SourceClass,
};
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::query::v1::{
    CodeBlock, CodeLine, CodeReference, CodeResponse, ContainingFunction, Function,
    FunctionNameRole, ReferenceKind, RelationSupport, RowSupport,
};
use precision_visible_text::visible_on_one_line;

use super::ListedPage;
use super::constants::COMMENT_PREFIX;
use super::instruction_row::{address, instruction_row, page_end};
use super::quoted_text::quoted;

/// The rows of one page of the code of a function or of a range.
pub(super) fn code_listing(response: &CodeResponse, page: ListedPage) -> Vec<String> {
    let shown = response.function.as_option().map(|function| function.entry);
    let mut lines = Vec::new();
    if page.header
        && let Some(function) = response.function.as_option()
    {
        function_header(function, response, &mut lines);
    }
    for line in &response.lines {
        let instruction = &*line.instruction;
        if let Some(block) = line.block.as_option() {
            lines.push(COMMENT_PREFIX.trim_end().to_owned());
            lines.push(block_header(instruction.address, block, shown));
        }
        lines.extend(line.names.iter().map(|name| {
            let role = name_role(name.role.as_known());
            let text = visible_on_one_line(&name.name);
            // A label stands above its address; a name inside the line states where it is.
            match name.address.filter(|&found| found != instruction.address) {
                Some(inside) => format!("{COMMENT_PREFIX}at {}: {text}{role}", address(inside)),
                None => format!("{text}:{role}"),
            }
        }));
        comment_lines(line, &mut lines);
        lines.push(instruction_row(instruction, &note(line)));
    }
    page_end(
        response.lines.len(),
        &response.refusals,
        &response.next_page_token,
        page.next_token,
        &mut lines,
    );
    lines
}

/// What the answer says of the function, ahead of its code.
fn function_header(function: &Function, response: &CodeResponse, lines: &mut Vec<String>) {
    let coverage = match function.coverage.as_known() {
        Some(RowSupport::ROW_SUPPORT_CLAIM) => "claimed coverage",
        Some(RowSupport::ROW_SUPPORT_CONTESTED) => "contested coverage",
        _ => "report candidate",
    };
    let blocks = function
        .block_count
        .map_or_default(|count| format!(", blocks of the report: {count}"));
    lines.push(format!(
        "{COMMENT_PREFIX}function {}, {coverage}{blocks}",
        address(function.entry)
    ));
    lines.extend(function.names.iter().map(|name| {
        let role = name_role(name.role.as_known());
        format!(
            "{COMMENT_PREFIX}name: {}{role}",
            visible_on_one_line(&name.name)
        )
    }));
    if let Some(import) = &function.import {
        lines.push(format!(
            "{COMMENT_PREFIX}thunk of {}",
            visible_on_one_line(import)
        ));
    }
    lines.extend(function.returns.iter().filter_map(|claimed| {
        let behavior = match claimed.behavior.as_known()? {
            ReturnBehavior::RETURN_BEHAVIOR_RETURNS => "returns",
            ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN => "does not return",
            ReturnBehavior::RETURN_BEHAVIOR_UNSPECIFIED => return None,
        };
        let contested = match claimed.support.as_known() {
            Some(RowSupport::ROW_SUPPORT_CONTESTED) => " [contested]",
            _ => "",
        };
        Some(format!("{COMMENT_PREFIX}claims: {behavior}{contested}"))
    }));
    if response.containing_functions.len() > 1 {
        let queried = response
            .address
            .as_option()
            .map_or(function.entry, |queried| queried.address);
        lines.push(format!(
            "{COMMENT_PREFIX}{} is held by {}",
            address(queried),
            list(response.containing_functions.iter().copied())
        ));
    }
}

fn block_header(start: u64, block: &CodeBlock, shown: Option<u64>) -> String {
    let mut header = format!("{COMMENT_PREFIX}block {}", address(start));
    if !block.sources.is_empty() {
        let sources: Vec<_> = block
            .sources
            .iter()
            .map(|source| {
                let kind = match source.kind.as_known() {
                    Some(ReferenceKind::REFERENCE_KIND_SWITCH_CASE) => {
                        format!("case {}", numbers(&source.cases))
                    }
                    Some(ReferenceKind::REFERENCE_KIND_BRANCH) => "branch".to_owned(),
                    _ => "jump".to_owned(),
                };
                let marker = support_marker(source.support.as_known())
                    .map_or_default(|marker| format!(", {marker}"));
                format!("{} ({kind}{marker})", address(source.source))
            })
            .collect();
        header.push_str(", from ");
        header.push_str(&sources.join(", "));
    }
    if let Some(shown) = shown {
        let own = block.functions.iter().find(|holder| holder.entry == shown);
        header.push_str(&coverage_of(own));
        let others = holders(
            block
                .functions
                .iter()
                .filter(|holder| holder.entry != shown),
        );
        if !others.is_empty() {
            header.push_str("; shared with ");
            header.push_str(&others);
        }
    } else if block.functions.is_empty() {
        header.push_str("; in no function");
    } else {
        header.push_str("; in ");
        header.push_str(&holders(block.functions.iter()));
    }
    header
}

/// What claims say of the coverage of the function shown, nothing for one the report alone gives.
fn coverage_of(holder: Option<&ContainingFunction>) -> String {
    match holder.and_then(|holder| holder.support.as_known()) {
        Some(RowSupport::ROW_SUPPORT_CLAIM) => "; claimed coverage".to_owned(),
        Some(RowSupport::ROW_SUPPORT_CONTESTED) => "; contested coverage".to_owned(),
        _ => String::new(),
    }
}

/// The entries of the holders, each with what claims say of it beside it.
fn holders<'a>(holders: impl Iterator<Item = &'a ContainingFunction>) -> String {
    holders
        .map(|holder| {
            let marker = support_marker(holder.support.as_known())
                .map_or_default(|marker| format!(" ({marker})"));
            format!("{}{marker}", address(holder.entry))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn comment_lines(line: &CodeLine, lines: &mut Vec<String>) {
    for comment in &line.comments {
        // A comment without a word is a decision of a human.
        let source = match comment.source.as_known() {
            Some(SourceClass::SOURCE_CLASS_HUMAN_DECISION) => "",
            Some(SourceClass::SOURCE_CLASS_LLM_DECISION) => " [llm]",
            Some(SourceClass::SOURCE_CLASS_DEBUG_INFORMATION) => " [debug information]",
            Some(SourceClass::SOURCE_CLASS_IMPORTED_SOURCE) => " [imported source]",
            Some(SourceClass::SOURCE_CLASS_TYPE_LIBRARY) => " [type library]",
            Some(SourceClass::SOURCE_CLASS_LIBRARY_SIGNATURE) => " [library signature]",
            Some(SourceClass::SOURCE_CLASS_FOREIGN_IMPORT) => " [import or export name]",
            Some(SourceClass::SOURCE_CLASS_DYNAMIC_OBSERVATION) => " [observed]",
            Some(SourceClass::SOURCE_CLASS_BINARY_DERIVED_PROOF) => " [proof]",
            Some(SourceClass::SOURCE_CLASS_ANALYSIS_HEURISTIC) => " [heuristic]",
            Some(SourceClass::SOURCE_CLASS_LLM_SUGGESTION) => " [llm suggestion]",
            Some(SourceClass::SOURCE_CLASS_UNSPECIFIED) | None => " [unknown source]",
        };
        let place = if comment.address == line.instruction.address {
            String::new()
        } else {
            format!("at {}: ", address(comment.address))
        };
        lines.push(format!(
            "{COMMENT_PREFIX}{place}{}{source}",
            visible_on_one_line(&comment.text)
        ));
    }
}

/// What the line refers to, in a few words: names, strings, the cases of a switch and what claims say.
fn note(line: &CodeLine) -> String {
    let text = line.instruction.text.to_ascii_lowercase();
    let mut notes = Vec::new();
    let mut cases = Vec::new();
    for reference in &line.references {
        let destination = reference.destination.as_option();
        let mut words = Vec::new();
        if reference.kind.as_known() == Some(ReferenceKind::REFERENCE_KIND_SWITCH_CASE)
            && let Some(destination) = destination
        {
            words.push(written(destination));
            if !reference.cases.is_empty() {
                words.push(format!("(case {})", numbers(&reference.cases)));
            }
            words.extend(labels(reference));
            words.extend(markers(&reference.relations));
            cases.push(words.join(" "));
            continue;
        }
        // A destination the instruction does not show is written beside it.
        if let Some(destination) = destination
            && !shows(&text, destination)
        {
            words.push(written(destination));
        }
        words.extend(labels(reference));
        words.extend(markers(&reference.relations));
        if !words.is_empty() {
            notes.push(words.join(" "));
        }
    }
    if !cases.is_empty() {
        notes.push(format!("switch: {}", cases.join(", ")));
    }
    notes.join(", ")
}

/// Whether the instruction `text`, in lowercase, shows the runtime address of `destination`.
fn shows(text: &str, destination: &StagedAddress) -> bool {
    destination.stage.as_known() == Some(ImageStage::IMAGE_STAGE_RUNTIME_IMAGE)
        && text.contains(&format!("{:x}", destination.address))
}

/// An address of the runtime image as the listing writes it, and one of the file as such.
fn written(destination: &StagedAddress) -> String {
    match destination.stage.as_known() {
        Some(ImageStage::IMAGE_STAGE_FILE_IMAGE) => {
            format!("file offset {}", address(destination.address))
        }
        _ => address(destination.address),
    }
}

/// The names of the destination, the import and the strings there.
fn labels(reference: &CodeReference) -> Vec<String> {
    let named = reference.destination_names.iter().map(|name| {
        let text = visible_on_one_line(&name.name);
        format!("{text}{}", name_role(name.role.as_known()))
    });
    let import = reference
        .import
        .as_deref()
        .map(|import| visible_on_one_line(import).into_owned());
    let strings = reference.strings.iter().map(|string| {
        let wide = match string.encoding.as_known() {
            Some(StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE) => "L",
            _ => "",
        };
        format!("{wide}{}", quoted(&string.text))
    });
    named.chain(import).chain(strings).collect()
}

/// One marker for each relation a claim speaks of.
fn markers(relations: &[RelationSupport]) -> Vec<String> {
    relations
        .iter()
        .filter_map(|relation| {
            let support = support_marker(relation.support.as_known())?;
            let name = match relation.relation.as_known() {
                Some(CrossReferenceKind::CROSS_REFERENCE_KIND_CALL) => "call",
                Some(CrossReferenceKind::CROSS_REFERENCE_KIND_JUMP) => "jump",
                _ => "data",
            };
            Some(format!("[{name} {support}]"))
        })
        .collect()
}

/// What a claim says of a statement, nothing for one the report alone records.
fn support_marker(support: Option<RowSupport>) -> Option<&'static str> {
    match support? {
        RowSupport::ROW_SUPPORT_CLAIM => Some("claimed"),
        RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM => Some("excluded by claim"),
        RowSupport::ROW_SUPPORT_CONTESTED => Some("contested"),
        RowSupport::ROW_SUPPORT_REPORT_CANDIDATE | RowSupport::ROW_SUPPORT_UNSPECIFIED => None,
    }
}

fn name_role(role: Option<FunctionNameRole>) -> &'static str {
    match role {
        Some(FunctionNameRole::FUNCTION_NAME_ROLE_ALIAS) => " (alias)",
        Some(FunctionNameRole::FUNCTION_NAME_ROLE_CONTESTED) => " (contested)",
        _ => "",
    }
}

fn list(addresses: impl Iterator<Item = u64>) -> String {
    addresses.map(address).collect::<Vec<_>>().join(", ")
}

fn numbers(values: &[u32]) -> String {
    values
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
