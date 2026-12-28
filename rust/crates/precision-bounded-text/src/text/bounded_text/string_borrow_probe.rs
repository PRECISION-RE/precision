use std::io;

pub(super) struct StringBorrowProbe<'a>(pub(super) &'a str);

impl io::Write for StringBorrowProbe<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes != b"\"" {
            assert_eq!(bytes, self.0.as_bytes());
            assert!(std::ptr::eq(bytes.as_ptr(), self.0.as_ptr()));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
