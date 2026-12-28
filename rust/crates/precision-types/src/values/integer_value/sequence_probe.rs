use serde::{Serialize, ser::SerializeSeq};

pub(super) struct SequenceProbe {
    pub(super) announced: Option<usize>,
    pub(super) observed: usize,
}

impl SerializeSeq for SequenceProbe {
    type Ok = (Option<usize>, usize);
    type Error = serde::de::value::Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, _value: &T) -> Result<(), Self::Error> {
        self.observed += 1;
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok((self.announced, self.observed))
    }
}
