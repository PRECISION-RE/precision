/// Fixed stack storage for each bounded input read.
pub(super) const INPUT_READ_BUFFER_BYTES: usize = 16 * 1024;

/// Factor the buffer of an input grows by once the file passes its announced length.
pub(super) const INPUT_BUFFER_GROWTH_FACTOR: u64 = 2;
