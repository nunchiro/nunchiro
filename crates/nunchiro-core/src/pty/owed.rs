//! For tests: a holder that has not answered.
impl super::Pty {
    /// The holder owes `late` replies: until they are in, it is sent nothing.
    pub(crate) fn owe(&mut self, late: usize) {
        self.link.get_mut().unwrap().late = late;
    }
}
