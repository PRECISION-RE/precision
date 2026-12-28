use clap::ArgMatches;
use clap::parser::ValueSource;
use precision_contract_projection::{ArgumentKind, Cardinality, CliArgument, CliCommand};
use serde_json::{Map, Number, Value};

use crate::constants::HEXADECIMAL_PREFIX;
use crate::enum_names::EnumNames;
use crate::error::CommandLineError;
use crate::leaf_argument::LeafArgument;

/// Builds the `ProtoJSON` request of an invocation from what the command line gave.
///
/// A 64-bit value is written as a decimal string, as `ProtoJSON` writes it; an unsigned number may be given in
/// hexadecimal. A message argument is an object of its fields, present only when one of them was given.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RequestBuilder;

impl RequestBuilder {
    /// The request object of `command` for the matches of its arguments.
    pub(crate) fn build(
        command: &CliCommand,
        matches: &ArgMatches,
    ) -> Result<Value, CommandLineError> {
        Ok(Value::Object(
            Self::object(command.arguments(), "", matches)?.unwrap_or_default(),
        ))
    }

    fn object(
        arguments: &[CliArgument],
        prefix: &str,
        matches: &ArgMatches,
    ) -> Result<Option<Map<String, Value>>, CommandLineError> {
        let mut object = Map::new();
        for argument in arguments {
            let id = format!("{prefix}{}", argument.name());
            if LeafArgument::expands(argument) {
                if let Some(child) = Self::object(argument.members(), &format!("{id}-"), matches)? {
                    object.insert(argument.json_name().to_owned(), Value::Object(child));
                }
            } else if let Some(value) = Self::value(argument, &id, matches)? {
                object.insert(argument.json_name().to_owned(), value);
            }
        }
        Ok((!object.is_empty()).then_some(object))
    }

    /// The value the command line gave to the argument, `None` when it gave none.
    fn value(
        argument: &CliArgument,
        id: &str,
        matches: &ArgMatches,
    ) -> Result<Option<Value>, CommandLineError> {
        if matches
            .value_source(id)
            .is_none_or(|source| source == ValueSource::DefaultValue)
        {
            return Ok(None);
        }
        match (argument.cardinality(), argument.kind()) {
            (Cardinality::Single, ArgumentKind::Boolean) => {
                Ok(Some(Value::Bool(matches.get_flag(id))))
            }
            (Cardinality::Repeated, kind) => {
                let items = matches
                    .get_many::<String>(id)
                    .map(|texts| {
                        texts
                            .map(|text| Self::scalar(kind, id, text))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?;
                Ok(items.map(Value::Array))
            }
            (Cardinality::Map { .. }, kind) => {
                let entries = matches
                    .get_many::<String>(id)
                    .map(|texts| Self::entries(kind, id, texts))
                    .transpose()?;
                Ok(entries.map(Value::Object))
            }
            (_, kind) => matches
                .get_one::<String>(id)
                .map(|text| Self::scalar(kind, id, text))
                .transpose(),
        }
    }

    fn entries<'a>(
        kind: &ArgumentKind,
        id: &str,
        texts: impl Iterator<Item = &'a String>,
    ) -> Result<Map<String, Value>, CommandLineError> {
        let mut entries = Map::new();
        for text in texts {
            let (key, value) = text
                .split_once('=')
                .ok_or_else(|| Self::invalid(id, text, "KEY=VALUE"))?;
            entries.insert(key.to_owned(), Self::scalar(kind, id, value)?);
        }
        Ok(entries)
    }

    /// One value of an argument, in the form `ProtoJSON` gives its kind.
    fn scalar(kind: &ArgumentKind, id: &str, text: &str) -> Result<Value, CommandLineError> {
        match kind {
            ArgumentKind::Text | ArgumentKind::Bytes => Ok(Value::String(text.to_owned())),
            ArgumentKind::Boolean => text
                .parse::<bool>()
                .map(Value::Bool)
                .map_err(|_| Self::invalid(id, text, "true or false")),
            ArgumentKind::Signed32 => text
                .parse::<i32>()
                .map(|number| Value::Number(number.into()))
                .map_err(|_| Self::invalid(id, text, "a 32-bit integer")),
            ArgumentKind::Unsigned32 => Self::unsigned(text)
                .and_then(|number| u32::try_from(number).ok())
                .map(|number| Value::Number(number.into()))
                .ok_or_else(|| Self::invalid(id, text, "an unsigned 32-bit number")),
            ArgumentKind::Signed64 => text
                .parse::<i64>()
                .map(|number| Value::String(number.to_string()))
                .map_err(|_| Self::invalid(id, text, "a 64-bit integer")),
            ArgumentKind::Unsigned64 => Self::unsigned(text)
                .map(|number| Value::String(number.to_string()))
                .ok_or_else(|| Self::invalid(id, text, "an unsigned 64-bit number")),
            ArgumentKind::Float | ArgumentKind::Double => text
                .parse::<f64>()
                .ok()
                .and_then(Number::from_f64)
                .map(Value::Number)
                .ok_or_else(|| Self::invalid(id, text, "a decimal number")),
            ArgumentKind::Enumeration(values) => EnumNames::of(values)
                .into_iter()
                .find(|(short, _)| short == text)
                .map(|(_, full)| Value::String(full))
                .ok_or_else(|| Self::invalid(id, text, "a value of the enumeration")),
            ArgumentKind::Message(_) => {
                serde_json::from_str(text).map_err(|_| Self::invalid(id, text, "a JSON value"))
            }
        }
    }

    /// An unsigned number written in decimal or in hexadecimal with the prefix `0x`.
    fn unsigned(text: &str) -> Option<u64> {
        match text
            .strip_prefix(HEXADECIMAL_PREFIX)
            .or_else(|| text.strip_prefix("0X"))
        {
            Some(digits) => u64::from_str_radix(digits, 16).ok(),
            None => text.parse().ok(),
        }
    }

    fn invalid(id: &str, text: &str, expected: &'static str) -> CommandLineError {
        CommandLineError::InvalidValue {
            argument: id.to_owned(),
            value: text.to_owned(),
            expected,
        }
    }
}
