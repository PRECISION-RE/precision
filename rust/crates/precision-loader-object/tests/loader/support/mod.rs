//! Synthetic PE32 images for the tests: assembled from the layout of the format, never from the output of the
//! loader.

mod blob;
mod image_builder;
mod sample;
mod section_spec;

pub(crate) use blob::Blob;
pub(crate) use image_builder::{IMAGE_BASE, ImageBuilder};
pub(crate) use sample::{
    CALLBACK_ONE, CALLBACK_TWO, IMPORT_OFFSET, SampleOptions, TABLES_RVA, address, sample_image,
};
pub(crate) use section_spec::{CODE, READ_ONLY_DATA, READ_WRITE_DATA, SectionSpec};
