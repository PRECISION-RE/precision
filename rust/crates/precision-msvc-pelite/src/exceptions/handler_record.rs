use precision_binary_model::VirtualAddress;

/// One catch handler entry: its type and handler pointer fields, and its scalar fields.
#[derive(Debug, Clone)]
pub(crate) struct HandlerRecord {
    /// Address of the entry.
    pub(crate) descriptor: VirtualAddress,
    /// Catch adjective flags.
    pub(crate) adjectives: u32,
    /// Address of the type descriptor pointer field.
    pub(crate) type_field: VirtualAddress,
    /// Displacement of the caught object from the frame.
    pub(crate) object_displacement: i32,
    /// Address of the handler code pointer field.
    pub(crate) handler_field: VirtualAddress,
}
