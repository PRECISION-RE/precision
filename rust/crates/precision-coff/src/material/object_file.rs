use object::read::coff::{CoffBigFile, CoffFile};

#[derive(Debug)]
pub(crate) enum ObjectFile<'data> {
    Ordinary(CoffFile<'data>),
    Big(CoffBigFile<'data>),
}

impl ObjectFile<'_> {
    pub(crate) fn record_count(&self) -> usize {
        match self {
            Self::Ordinary(file) => file.coff_symbol_table().len(),
            Self::Big(file) => file.coff_symbol_table().len(),
        }
    }
}
