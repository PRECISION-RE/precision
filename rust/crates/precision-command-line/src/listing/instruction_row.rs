use std::fmt::Write as _;

use precision_contract::precision::analysis::v1::InstructionLine;
use precision_contract::precision::pagination::v1::PageRefusal;

use super::constants::{
    ADDRESS_WIDTH, BYTES_WIDTH, COMMENT_PREFIX, END_OF_CODE, INSTRUCTION_WIDTH, MNEMONIC_WIDTH,
};

/// The row of one instruction: its address, its bytes, its mnemonic and operands, then the note when one is given.
pub(super) fn instruction_row(instruction: &InstructionLine, note: &str) -> String {
    let mut bytes = String::new();
    for (index, byte) in instruction.bytes.iter().enumerate() {
        if index != 0 {
            bytes.push(' ');
        }
        // Writing to a string cannot fail.
        let _ = write!(bytes, "{byte:02x}");
    }
    let text = match instruction.text.split_once(' ') {
        Some((mnemonic, operands)) => format!("{mnemonic:<MNEMONIC_WIDTH$} {operands}"),
        None => instruction.text.clone(),
    };
    let address = instruction.address;
    let row = format!("{address:0ADDRESS_WIDTH$x}  {bytes:<BYTES_WIDTH$}  ");
    if note.is_empty() {
        format!("{row}{text}")
    } else {
        format!("{row}{text:<INSTRUCTION_WIDTH$} {COMMENT_PREFIX}{note}")
    }
}

/// An address as the listings write it.
pub(super) fn address(address: u64) -> String {
    format!("{address:#0width$x}", width = ADDRESS_WIDTH + "0x".len())
}

/// One row for each instruction the page could not hold, and one for the token of the next page when asked.
///
/// A last page without any instruction says that the code ends there.
pub(super) fn page_end(
    instructions: usize,
    refusals: &[PageRefusal],
    next_page_token: &str,
    show_token: bool,
    lines: &mut Vec<String>,
) {
    lines.extend(refusals.iter().map(|refusal| {
        let item = refusal
            .item_id
            .parse()
            .map_or_else(|_| refusal.item_id.clone(), address);
        format!(
            "{COMMENT_PREFIX}{item} is not shown: {} allows {} bytes and it needs {}",
            refusal.bound, refusal.limit, refusal.attempted
        )
    }));
    if instructions == 0 && refusals.is_empty() && next_page_token.is_empty() {
        lines.push(format!("{COMMENT_PREFIX}{END_OF_CODE}"));
    }
    if show_token && !next_page_token.is_empty() {
        lines.push(format!(
            "{COMMENT_PREFIX}next page: --page-token {next_page_token}"
        ));
    }
}
