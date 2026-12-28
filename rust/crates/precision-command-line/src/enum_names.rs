use crate::constants::UNSPECIFIED_SUFFIX;

/// The names an enumeration is spelled with on the command line.
///
/// A value is written without the prefix its siblings share, in lowercase and with hyphens, so
/// `IMAGE_STAGE_RUNTIME_IMAGE` is `runtime-image`. The value that stands for "not declared" is not offered.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EnumNames;

impl EnumNames {
    /// The pairs of the short name and the name of the value, for each value of `values` but the undeclared one.
    #[must_use]
    pub(crate) fn of(values: &[String]) -> Vec<(String, String)> {
        let prefix = Self::shared_prefix(values);
        values
            .iter()
            .filter(|value| !value.ends_with(UNSPECIFIED_SUFFIX))
            .map(|value| {
                let short = value
                    .strip_prefix(&prefix)
                    .unwrap_or(value)
                    .to_ascii_lowercase()
                    .replace('_', "-");
                (short, value.clone())
            })
            .collect()
    }

    /// The longest prefix of all the names that ends with an underscore.
    fn shared_prefix(values: &[String]) -> String {
        let Some(first) = values.first() else {
            return String::new();
        };
        let common = values.iter().skip(1).fold(first.len(), |length, value| {
            first
                .bytes()
                .zip(value.bytes())
                .take(length)
                .take_while(|(left, right)| left == right)
                .count()
        });
        first
            .get(..common)
            .and_then(|shared| {
                shared
                    .rfind('_')
                    .and_then(|end| shared.get(..=end))
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::EnumNames;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn the_prefix_the_values_share_is_dropped_and_the_rest_is_kebab_case() {
        let pairs = EnumNames::of(&names(&[
            "IMAGE_STAGE_UNSPECIFIED",
            "IMAGE_STAGE_FILE_IMAGE",
            "IMAGE_STAGE_RUNTIME_IMAGE",
        ]));

        assert_eq!(
            pairs,
            [
                ("file-image".to_owned(), "IMAGE_STAGE_FILE_IMAGE".to_owned()),
                (
                    "runtime-image".to_owned(),
                    "IMAGE_STAGE_RUNTIME_IMAGE".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn the_prefix_ends_at_an_underscore_even_when_the_values_share_more_letters() {
        let pairs = EnumNames::of(&names(&["MODE_UNSPECIFIED", "MODE_FAST", "MODE_FASTER"]));

        let shorts: Vec<&str> = pairs.iter().map(|(short, _)| short.as_str()).collect();
        assert_eq!(shorts, ["fast", "faster"]);
    }

    #[test]
    fn an_enumeration_of_one_value_keeps_its_whole_name() {
        let pairs = EnumNames::of(&names(&["ONLY"]));

        assert_eq!(pairs, [("only".to_owned(), "ONLY".to_owned())]);
    }
}
