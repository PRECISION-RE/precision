use serde::Serialize;

use super::canonical_sink::CanonicalSink;
use super::discard::Discard;
use super::error::Refusal;
use super::member_order::MemberOrder;
use super::pass::{MapOrder, Pass, Selection};
use super::shape::Shape;
use super::standing::Standing;
use super::value_serializer::ValueSerializer;
use super::writer::Writer;
use crate::codec::RecordError;

impl<S: CanonicalSink> Writer<'_, S> {
    /// Writes the members of a struct, one serialization of `value` for each when the declaration is out of order.
    ///
    /// A repeated name keeps its first member; a later one is written apart so that its content is still refused.
    pub(super) fn struct_members<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
        variant: Option<&'static str>,
        names: &[&'static str],
    ) -> Result<(), Refusal> {
        if let Some(variant) = variant {
            self.bytes(b"{");
            self.name(variant);
        }
        self.bytes(b"{");
        if MemberOrder::is_canonical(names) {
            self.members_of(
                value,
                Pass::Struct {
                    variant,
                    names,
                    selection: Selection::Every,
                },
            )?;
        } else {
            let order = MemberOrder::of(names);
            let mut first = true;
            for position in order.written {
                self.separate(&mut first);
                let selection = Selection::Only {
                    position,
                    standing: Standing::Within,
                };
                self.members_of(
                    value,
                    Pass::Struct {
                        variant,
                        names,
                        selection,
                    },
                )?;
            }
            for position in order.dropped {
                let selection = Selection::Only {
                    position,
                    standing: Standing::Alone,
                };
                self.nested(&mut Discard).members_of(
                    value,
                    Pass::Struct {
                        variant,
                        names,
                        selection,
                    },
                )?;
            }
        }
        self.bytes(b"}");
        if variant.is_some() {
            self.bytes(b"}");
        }
        Ok(())
    }

    /// Writes the members of a map.
    ///
    /// Keys in canonical order stream their values.
    /// Other keys leave each value written apart until all are known.
    pub(super) fn map_members<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
        names: &[String],
    ) -> Result<(), Refusal> {
        self.bytes(b"{");
        if MemberOrder::is_canonical(names) {
            self.members_of(
                value,
                Pass::Map {
                    names,
                    order: MapOrder::AsSerialized,
                },
            )?;
        } else {
            let order = MemberOrder::of(names);
            let mut dropped = vec![false; names.len()];
            for &position in &order.dropped {
                if let Some(flag) = dropped.get_mut(position) {
                    *flag = true;
                }
            }
            let mut values = vec![Vec::new(); names.len()];
            self.members_of(
                value,
                Pass::Map {
                    names,
                    order: MapOrder::Apart {
                        dropped: &dropped,
                        values: &mut values,
                    },
                },
            )?;
            let mut first = true;
            for position in order.written {
                let (Some(name), Some(written)) = (names.get(position), values.get(position))
                else {
                    continue;
                };
                self.separate(&mut first);
                self.name(name);
                self.bytes(written);
            }
        }
        self.bytes(b"}");
        Ok(())
    }

    /// Serializes `value` once more, for the members `pass` selects.
    fn members_of<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
        pass: Pass<'_>,
    ) -> Result<(), Refusal> {
        match value.serialize(ValueSerializer::new(self, Standing::Within, pass))? {
            Shape::Members => Ok(()),
            Shape::Written | Shape::Struct { .. } | Shape::Map { .. } => {
                Err(RecordError::ChangedWhileWritten.into())
            }
        }
    }
}
