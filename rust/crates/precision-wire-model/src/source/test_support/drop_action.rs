#[derive(Debug)]
pub(crate) struct DropAction<F: FnOnce()>(pub(crate) Option<F>);

impl<F: FnOnce()> Drop for DropAction<F> {
    fn drop(&mut self) {
        if let Some(action) = self.0.take() {
            action();
        }
    }
}
