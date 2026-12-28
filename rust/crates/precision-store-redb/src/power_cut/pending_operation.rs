/// A change of the disk image that no sync has flushed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PendingOperation {
    /// Bytes written at an offset.
    Write { offset: u64, data: Vec<u8> },
    /// The image resized.
    SetLength { length: u64 },
}

impl PendingOperation {
    /// Applies the change to `image`, growing it with zeros when it writes past the end.
    pub(super) fn apply(&self, image: &mut Vec<u8>) {
        match self {
            Self::Write { offset, data } => {
                let start = usize::try_from(*offset).unwrap_or(usize::MAX);
                let end = start.saturating_add(data.len());
                if image.len() < end {
                    image.resize(end, 0);
                }
                if let Some(target) = image.get_mut(start..end) {
                    target.copy_from_slice(data);
                }
            }
            Self::SetLength { length } => {
                image.resize(usize::try_from(*length).unwrap_or(usize::MAX), 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PendingOperation;

    #[test]
    fn a_write_past_the_end_grows_the_image_with_zeros() {
        let mut image = vec![1, 2];
        PendingOperation::Write {
            offset: 4,
            data: vec![9],
        }
        .apply(&mut image);
        assert_eq!(image, [1, 2, 0, 0, 9]);
    }

    #[test]
    fn a_write_inside_the_image_replaces_the_bytes() {
        let mut image = vec![1, 2, 3, 4];
        PendingOperation::Write {
            offset: 1,
            data: vec![7, 8],
        }
        .apply(&mut image);
        assert_eq!(image, [1, 7, 8, 4]);
    }

    #[test]
    fn resizing_truncates_or_zero_fills() {
        let mut image = vec![1, 2, 3];
        PendingOperation::SetLength { length: 2 }.apply(&mut image);
        assert_eq!(image, [1, 2]);
        PendingOperation::SetLength { length: 4 }.apply(&mut image);
        assert_eq!(image, [1, 2, 0, 0]);
    }
}
