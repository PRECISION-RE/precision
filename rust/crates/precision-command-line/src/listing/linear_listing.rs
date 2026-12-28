use precision_contract::precision::analysis::v1::DisassembleLinearResponse;

use super::ListedPage;
use super::constants::COMMENT_PREFIX;
use super::instruction_row::{address, instruction_row, page_end};

/// The rows of one page of the linear disassembly of a section.
pub(super) fn linear_listing(
    response: &DisassembleLinearResponse,
    page: ListedPage,
) -> Vec<String> {
    let mut lines = Vec::with_capacity(response.lines.len());
    if page.header {
        lines.push(format!(
            "{COMMENT_PREFIX}linear disassembly of {} bytes from {}",
            response.byte_count,
            address(response.start_address)
        ));
    }
    lines.extend(response.lines.iter().map(|line| instruction_row(line, "")));
    page_end(
        response.lines.len(),
        &response.refusals,
        &response.next_page_token,
        page.next_token,
        &mut lines,
    );
    lines
}
