/// What a machine should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Want {
    Awake,
    Asleep,
}

/// The machine's own process, which outlives the service that started it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Process {
    None,
    /// Started, with neither a kernel nor a memory file loaded.
    Empty,
    Paused,
    Running,
}

/// The machine's memory file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Memory {
    None,
    /// Written whole, and the machine has not run since.
    Ready,
    /// Loaded, or about to be. The process that loaded it still reads from
    /// it, and the next save is written over a copy of it.
    Used,
}

/// Whether the system inside answers. Asked only of a running machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    Yes,
    NotYet,
    /// It has had all the time it gets.
    TooLate,
}

/// All that is known of a machine: its files and its process, looked at
/// afresh before every step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Seen {
    pub process: Process,
    pub memory: Memory,
    /// The memory file was written on this kernel, processor and
    /// Firecracker, the only ones it can be loaded on.
    pub fits: bool,
    /// The disk as it was before a wake is still beside the disk.
    pub before: bool,
    pub network: bool,
    pub answer: Answer,
    /// The step just tried failed.
    pub failed: Option<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Clone the disk, so that a wake can be undone.
    KeepDisk,
    /// Put the disk back as it was before a wake.
    PutDiskBack,
    /// The wake is done: drop the disk as it was before.
    DropKept,
    /// Delete the memory file.
    DropMemory,
    /// Start the process and boot from the disk.
    Boot,
    /// Start the process with nothing loaded.
    Spawn,
    /// Mark the memory file used, on disk.
    MarkUsed,
    /// Load the memory file and run.
    Load,
    OpenNetwork,
    ShutNetwork,
    /// Ask again whether the system inside answers.
    Wait,
    /// Have the system inside write everything out and hold its disk
    /// still, then stop its processors.
    Pause,
    /// Undo a pause.
    Resume,
    /// Write the memory of a paused machine to its file.
    Save,
    /// End the process.
    End,
}

/// The one step that brings the machine closer to what is wanted, or none
/// when it is there.
pub fn next(want: Want, seen: &Seen) -> Option<Step> {
    match seen.process {
        Process::None => without_process(want, seen),
        Process::Empty => Some(empty(want, seen)),
        Process::Paused => Some(paused(want, seen)),
        Process::Running => running(want, seen),
    }
}

fn without_process(want: Want, seen: &Seen) -> Option<Step> {
    match (seen.memory, seen.before) {
        // It was loaded and its process ended before it answered.
        (Memory::Used | Memory::None, true) => return Some(Step::PutDiskBack),
        // It ran and ended without being put to sleep.
        (Memory::Used, false) => return Some(Step::DropMemory),
        _ => {}
    }
    if want == Want::Asleep {
        // Nothing was loaded, so the clone is the disk over again.
        return seen.before.then_some(Step::DropKept);
    }
    if seen.network {
        return Some(Step::ShutNetwork);
    }
    Some(match seen.memory {
        Memory::Ready if !seen.fits => Step::DropMemory,
        Memory::Ready if !seen.before => Step::KeepDisk,
        Memory::Ready => Step::Spawn,
        _ => Step::Boot,
    })
}

fn empty(want: Want, seen: &Seen) -> Step {
    if !seen.before || seen.failed == Some(Step::Load) {
        return Step::End;
    }
    match (seen.memory, want) {
        (Memory::Ready, Want::Awake) => Step::MarkUsed,
        // Marked and not loaded: a process that has loaded a file is no
        // longer empty, and one that failed to has ended. A marked file is
        // good for this one load, so it is loaded even to be saved again.
        (Memory::Used, _) => Step::Load,
        (Memory::Ready, Want::Asleep) | (Memory::None, _) => Step::End,
    }
}

fn paused(want: Want, seen: &Seen) -> Step {
    match (want, seen.memory) {
        (Want::Asleep, Memory::Ready) => Step::End,
        // It sleeps without its memory. Its disk was written out first.
        (Want::Asleep, _) if seen.failed == Some(Step::Save) => Step::End,
        (Want::Asleep, _) => Step::Save,
        // The file was finished, and stays what the next save goes over.
        (Want::Awake, Memory::Ready) => Step::MarkUsed,
        (Want::Awake, _) => Step::Resume,
    }
}

fn running(want: Want, seen: &Seen) -> Option<Step> {
    let waking = seen.before;
    if !waking && !seen.network {
        return Some(Step::OpenNetwork);
    }
    match seen.answer {
        Answer::NotYet => Some(Step::Wait),
        // Its memory goes with it: a machine that does not answer would
        // not after a sleep either.
        Answer::TooLate => Some(Step::End),
        Answer::Yes if waking => Some(Step::DropKept),
        Answer::Yes if want == Want::Awake => None,
        Answer::Yes if seen.failed == Some(Step::Pause) => Some(Step::End),
        Answer::Yes => Some(Step::Pause),
    }
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
