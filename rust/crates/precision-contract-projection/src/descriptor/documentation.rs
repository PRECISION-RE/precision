use std::collections::HashMap;

use buffa_descriptor::generated::descriptor::{
    DescriptorProto, EnumDescriptorProto, FileDescriptorProto, ServiceDescriptorProto,
};

use super::constants::{
    ENUM_VALUE, FILE_ENUM_TYPE, FILE_MESSAGE_TYPE, FILE_SERVICE, MESSAGE_ENUM_TYPE, MESSAGE_FIELD,
    MESSAGE_NESTED_TYPE, SERVICE_METHOD,
};

/// The comments written before the elements of a contract, by full name of the element.
///
/// A field or a method is named by its message or service, a dot and its own name.
#[derive(Debug, Clone, Default)]
pub(crate) struct DocumentationIndex {
    by_symbol: HashMap<String, String>,
}

impl DocumentationIndex {
    /// The comments of `files`; a set compiled without source information has none.
    pub(crate) fn build(files: &[FileDescriptorProto]) -> Self {
        let mut index = Self::default();
        for file in files {
            let Some(info) = file.source_code_info.as_option() else {
                continue;
            };
            let comments: HashMap<&[i32], &str> = info
                .location
                .iter()
                .filter_map(|location| {
                    location
                        .leading_comments
                        .as_deref()
                        .map(|comment| (location.path.as_slice(), comment))
                })
                .collect();
            let package = file.package.as_deref().unwrap_or_default();
            let mut walker = Walker {
                comments: &comments,
                out: &mut index.by_symbol,
            };
            for (position, message) in file.message_type.iter().enumerate() {
                walker.message(package, &[FILE_MESSAGE_TYPE, index_of(position)], message);
            }
            for (position, enumeration) in file.enum_type.iter().enumerate() {
                walker.enumeration(package, &[FILE_ENUM_TYPE, index_of(position)], enumeration);
            }
            for (position, service) in file.service.iter().enumerate() {
                walker.service(package, &[FILE_SERVICE, index_of(position)], service);
            }
        }
        index
    }

    /// The comment written before the element `symbol`, normalized to plain lines.
    pub(crate) fn get(&self, symbol: &str) -> Option<&str> {
        self.by_symbol.get(symbol).map(String::as_str)
    }
}

struct Walker<'a, 'b> {
    comments: &'a HashMap<&'a [i32], &'a str>,
    out: &'b mut HashMap<String, String>,
}

impl Walker<'_, '_> {
    fn record(&mut self, symbol: &str, path: &[i32]) {
        if let Some(comment) = self.comments.get(path) {
            let text = normalized(comment);
            if !text.is_empty() {
                self.out.insert(symbol.to_owned(), text);
            }
        }
    }

    fn message(&mut self, scope: &str, path: &[i32], message: &DescriptorProto) {
        let name = join(scope, message.name.as_deref().unwrap_or_default());
        self.record(&name, path);
        for (position, field) in message.field.iter().enumerate() {
            let field_name = join(&name, field.name.as_deref().unwrap_or_default());
            self.record(&field_name, &extended(path, MESSAGE_FIELD, position));
        }
        for (position, nested) in message.nested_type.iter().enumerate() {
            self.message(
                &name,
                &extended(path, MESSAGE_NESTED_TYPE, position),
                nested,
            );
        }
        for (position, enumeration) in message.enum_type.iter().enumerate() {
            self.enumeration(
                &name,
                &extended(path, MESSAGE_ENUM_TYPE, position),
                enumeration,
            );
        }
    }

    fn enumeration(&mut self, scope: &str, path: &[i32], enumeration: &EnumDescriptorProto) {
        let name = join(scope, enumeration.name.as_deref().unwrap_or_default());
        self.record(&name, path);
        for (position, value) in enumeration.value.iter().enumerate() {
            let value_name = join(&name, value.name.as_deref().unwrap_or_default());
            self.record(&value_name, &extended(path, ENUM_VALUE, position));
        }
    }

    fn service(&mut self, scope: &str, path: &[i32], service: &ServiceDescriptorProto) {
        let name = join(scope, service.name.as_deref().unwrap_or_default());
        self.record(&name, path);
        for (position, method) in service.method.iter().enumerate() {
            let method_name = join(&name, method.name.as_deref().unwrap_or_default());
            self.record(&method_name, &extended(path, SERVICE_METHOD, position));
        }
    }
}

fn join(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        name.to_owned()
    } else {
        format!("{scope}.{name}")
    }
}

fn index_of(position: usize) -> i32 {
    i32::try_from(position).unwrap_or(i32::MAX)
}

fn extended(path: &[i32], field: i32, position: usize) -> Vec<i32> {
    let mut extended = path.to_vec();
    extended.push(field);
    extended.push(index_of(position));
    extended
}

/// A leading comment as plain lines: the space after each comment marker removed, the ends trimmed.
fn normalized(comment: &str) -> String {
    let lines: Vec<&str> = comment
        .lines()
        .map(|line| line.strip_prefix(' ').unwrap_or(line).trim_end())
        .collect();
    lines.join("\n").trim().to_owned()
}
