use std::convert::Infallible;

use justjson::parser::{JsonKind, ParseDelegate};
use justjson::{JsonNumber, JsonString};
use precision_contract_projection::TextOrigin;
use serde_json::Value;

use super::marked_answer::MarkedAnswer;
use super::text_marks::{TextMarks, origin_of, write_text};

/// A container of the answer that is being written.
pub(super) struct Frame<'m> {
    /// The schema of the container, `None` when the schema does not describe it.
    node: Option<&'m Value>,
    /// The schema of the value that comes next in an object.
    next: Option<&'m Value>,
    is_array: bool,
    /// The values written so far.
    written: usize,
}

/// Writes an answer as the parser reads it, once, with each marked value inside its mark.
///
/// Every value is met by its schema: nothing is copied without being looked at, so a member the schema does not
/// describe and a text that cannot be read are marked.
pub(super) struct MarkedWriter<'m> {
    marks: &'m TextMarks,
    frames: Vec<Frame<'m>>,
    pub(super) marked: MarkedAnswer,
}

impl<'m> MarkedWriter<'m> {
    pub(super) fn new(marks: &'m TextMarks) -> Self {
        Self {
            marks,
            frames: Vec::new(),
            marked: MarkedAnswer::default(),
        }
    }

    /// Separates the value about to be written from the one before it, and returns its schema.
    fn open_value(&mut self) -> Option<&'m Value> {
        let node = match self.frames.last() {
            None => Some(self.marks.root()),
            Some(frame) if frame.is_array => {
                if frame.written > 0 {
                    self.marked.text.push(',');
                }
                frame.node.and_then(|node| node.get("items"))
            }
            Some(frame) => frame.next,
        };
        node.map(|node| self.marks.resolved(node))
    }

    fn close_value(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            frame.written = frame.written.saturating_add(1);
        }
    }

    fn open(&mut self, is_array: bool) {
        let node = self.open_value();
        self.marked.text.push(if is_array { '[' } else { '{' });
        self.frames.push(Frame {
            node,
            next: None,
            is_array,
            written: 0,
        });
    }

    fn close(&mut self, bracket: char) {
        self.frames.pop();
        self.marked.text.push(bracket);
    }

    /// Writes the text of `string` as it stands in the answer, its escapes kept.
    fn copy(&mut self, string: &JsonString<'_>) {
        match string.as_json_str() {
            Some(source) => {
                self.marked.text.push('"');
                self.marked.text.push_str(source.as_str());
                self.marked.text.push('"');
            }
            None => self
                .marked
                .text
                .push_str(&Value::from(&*string.decode_if_needed()).to_string()),
        }
    }
}

impl<'a> ParseDelegate<'a> for &mut MarkedWriter<'_> {
    type Value = JsonKind;
    type Object = usize;
    type Array = usize;
    type Key = ();
    type Error = Infallible;

    fn null(&mut self) -> Result<JsonKind, Infallible> {
        self.open_value();
        self.marked.text.push_str("null");
        Ok(JsonKind::Null)
    }

    fn boolean(&mut self, value: bool) -> Result<JsonKind, Infallible> {
        self.open_value();
        self.marked
            .text
            .push_str(if value { "true" } else { "false" });
        Ok(JsonKind::Boolean)
    }

    fn number(&mut self, value: JsonNumber<'a>) -> Result<JsonKind, Infallible> {
        self.open_value();
        self.marked.text.push_str(value.source());
        Ok(JsonKind::Number)
    }

    fn string(&mut self, value: JsonString<'a>) -> Result<JsonKind, Infallible> {
        let node = self.open_value();
        match node.map_or(Some(TextOrigin::Mixed), origin_of) {
            Some(origin) => write_text(origin, &value.decode_if_needed(), &mut self.marked),
            None => self.copy(&value),
        }
        Ok(JsonKind::String)
    }

    fn begin_object(&mut self) -> Result<usize, Infallible> {
        self.open(false);
        Ok(0)
    }

    fn object_key(&mut self, object: &mut usize, key: JsonString<'a>) -> Result<(), Infallible> {
        if *object > 0 {
            self.marked.text.push(',');
        }
        self.copy(&key);
        self.marked.text.push(':');
        let name = key.decode_if_needed();
        if let Some(frame) = self.frames.last_mut() {
            frame.next = frame.node.and_then(|node| member_of(node, &name));
        }
        Ok(())
    }

    fn object_value(
        &mut self,
        object: &mut usize,
        (): (),
        _value: JsonKind,
    ) -> Result<(), Infallible> {
        *object = object.saturating_add(1);
        self.close_value();
        Ok(())
    }

    fn object_is_empty(&self, object: &usize) -> bool {
        *object == 0
    }

    fn end_object(&mut self, _object: usize) -> Result<JsonKind, Infallible> {
        self.close('}');
        Ok(JsonKind::Object)
    }

    fn begin_array(&mut self) -> Result<usize, Infallible> {
        self.open(true);
        Ok(0)
    }

    fn array_value(&mut self, array: &mut usize, _value: JsonKind) -> Result<(), Infallible> {
        *array = array.saturating_add(1);
        self.close_value();
        Ok(())
    }

    fn array_is_empty(&self, array: &usize) -> bool {
        *array == 0
    }

    fn end_array(&mut self, _array: usize) -> Result<JsonKind, Infallible> {
        self.close(']');
        Ok(JsonKind::Array)
    }

    fn kind_of(&self, value: &JsonKind) -> JsonKind {
        *value
    }
}

/// The schema of the member `name` of an object `node` describes.
fn member_of<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node.get("properties")
        .and_then(|properties| properties.get(name))
        .or_else(|| {
            node.get("additionalProperties")
                .filter(|values| values.is_object())
        })
}
