use precision_contract::precision::pagination::v1::PageRefusal;
use serde::Deserialize as _;

/// The member that opens the refusals of a page; no text of a page holds it, a quote in a string being escaped.
const REFUSALS_MEMBER_OPENING: &str = "\"refusals\":";

/// `page` with the limit and attempted of each refusal replaced by what `figures` states for its item.
/// Every other byte stays as it was.
///
/// For a surface whose budget holds on another measure than the handlers', to state the figures of its call.
/// A refusal `figures` states nothing for keeps its own.
/// `None` when the page holds no refusals that can be read.
#[must_use]
pub fn restate_refusals(
    page: &str,
    figures: impl Fn(&str) -> Option<(u64, u64)>,
) -> Option<String> {
    let start = page.find(REFUSALS_MEMBER_OPENING)? + REFUSALS_MEMBER_OPENING.len();
    let rest = page.get(start..)?;
    let mut read = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
    let array = read.next()?.ok()?;
    let end = start + read.byte_offset();
    let mut refusals = Vec::<PageRefusal>::deserialize(array).ok()?;
    if refusals.is_empty() {
        return None;
    }
    for refusal in &mut refusals {
        if let Some((limit, attempted)) = figures(&refusal.item_id) {
            refusal.limit = limit;
            refusal.attempted = attempted;
        }
    }
    let restated = serde_json::to_string(&refusals).ok()?;
    Some(format!(
        "{}{restated}{}",
        page.get(..start)?,
        page.get(end..)?
    ))
}

#[cfg(test)]
mod tests {
    use super::restate_refusals;

    #[test]
    fn only_the_figures_of_the_named_refusals_change() {
        let page = r#"{"lines":[{"text":"\"refusals\":[{}"}],"refusals":[{"itemId":"1","bound":"api-response-size","limit":"9","attempted":"10"},{"itemId":"2","bound":"api-response-size","limit":"9","attempted":"11"}],"nextPageToken":"t"}"#;

        let restated =
            restate_refusals(page, |item| (item == "2").then_some((30_000, 96_000))).unwrap();

        assert_eq!(
            restated,
            page.replace(
                r#""limit":"9","attempted":"11""#,
                r#""limit":"30000","attempted":"96000""#
            )
        );
    }

    #[test]
    fn a_page_without_a_refusal_has_no_figures_to_state() {
        assert_eq!(restate_refusals(r#"{"lines":[]}"#, |_| Some((1, 2))), None);
        assert_eq!(
            restate_refusals(r#"{"refusals":[]}"#, |_| Some((1, 2))),
            None
        );
    }

    #[test]
    fn a_figure_the_handlers_left_out_is_stated() {
        let page = r#"{"refusals":[{"itemId":"1","bound":"api-response-size"}]}"#;

        let restated = restate_refusals(page, |_| Some((0, 7))).unwrap();

        assert_eq!(
            restated,
            r#"{"refusals":[{"itemId":"1","bound":"api-response-size","attempted":"7"}]}"#
        );
    }
}
