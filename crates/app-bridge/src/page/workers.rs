//! What takes a while, away from the main thread and a little at a time: a
//! chat full of pictures would otherwise have them all read at once, each in
//! memory at its full size meanwhile.

use std::sync::Mutex;

type Job = Box<dyn FnOnce() + Send>;

/// How many jobs run at one time.
const FEW: usize = 2;

pub struct Workers {
    waiting: Mutex<(Vec<Job>, usize)>,
}

impl Workers {
    pub const fn new() -> Self {
        Self {
            waiting: Mutex::new((Vec::new(), 0)),
        }
    }

    /// The last asked for is done first, since that is what came into sight
    /// last. `starts` has something run on a thread of its own.
    pub fn has_done(
        &'static self,
        job: impl FnOnce() + Send + 'static,
        starts: impl FnOnce(Box<dyn FnOnce() + Send>),
    ) {
        let mut waiting = self.waiting.lock().expect("no job runs under the lock");
        waiting.0.push(Box::new(job));
        if waiting.1 < FEW {
            waiting.1 += 1;
            drop(waiting);
            starts(Box::new(|| self.works()));
        }
    }

    fn works(&self) {
        loop {
            let job = {
                let mut waiting = self.waiting.lock().expect("no job runs under the lock");
                let job = waiting.0.pop();
                if job.is_none() {
                    waiting.1 -= 1;
                }
                job
            };
            let Some(job) = job else { return };
            job();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_work_through_all_there_is_and_come_back_for_more() {
        static WORKERS: Workers = Workers::new();
        static DONE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut started: Vec<Job> = Vec::new();
        for job in 0..5 {
            WORKERS.has_done(
                move || DONE.lock().unwrap().push(job),
                |it| started.push(it),
            );
        }
        assert_eq!(started.len(), FEW);
        started.into_iter().for_each(|it| it());
        assert_eq!(*DONE.lock().unwrap(), [4, 3, 2, 1, 0]);

        let mut again = 0;
        WORKERS.has_done(|| (), |_| again += 1);
        assert_eq!(again, 1);
    }
}
