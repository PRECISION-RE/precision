use object::read::coff::ImportFile;

use super::object_file::ObjectFile;

#[derive(Debug)]
pub(crate) enum MaterialKind<'data> {
    Object(ObjectFile<'data>),
    Import {
        header: &'data object::pe::ImportObjectHeader,
        record: ImportFile<'data>,
    },
}
