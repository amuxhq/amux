//! How the messages that carry secrets print: without them, so one that
//! reaches a log line or a panic says nothing it should not.

impl std::fmt::Debug for crate::SharedEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedEntry")
            .field("name", &self.name)
            .field("stamp", &self.stamp)
            .field("bytes", &self.value.as_ref().map(Vec::len))
            .finish()
    }
}
