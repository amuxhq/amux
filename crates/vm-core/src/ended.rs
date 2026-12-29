/// Which machines the computer's kernel ended for want of memory, by its count of
/// all it ended for that. The kernel does not say which: a machine that ended
/// by itself as the count grew was one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// The count that is accounted for.
    count: u64,
}

impl Ended {
    pub fn new(count: u64) -> Self {
        Self { count }
    }

    /// Whether that is why a machine ended that was to stay awake, with the
    /// count at `count` since.
    pub fn for_memory(&mut self, count: u64) -> bool {
        // Fewer than before is a count that began again.
        let grew = count > self.count || (count > 0 && count < self.count);
        self.count = count;
        grew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_ends_as_the_kernel_ends_one_ran_out_of_memory() {
        let mut ended = Ended::new(3);
        assert!(!ended.for_memory(3), "it stopped by itself");
        assert!(ended.for_memory(4));
        assert!(!ended.for_memory(4), "that one is accounted for");
        assert!(!ended.for_memory(0), "the count began again");
        assert!(ended.for_memory(1));
    }
}
