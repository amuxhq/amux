//! Work a future hands off so the thread polling it can go on: to tokio's
//! blocking pool and timer inside a runtime, and done on the calling thread
//! where there is none.
//!
//! Outside a runtime there is nobody else to hold up and nothing to hand
//! the work to: a caller that polls such a future by itself, as a test that
//! drives a service's code one step at a time does, wants it done when the
//! poll returns. So code written on these, and on
//! [`process::finished`](crate::process::finished), runs the same either
//! way, and only the waiting differs.

use std::io;
use std::time::Duration;

/// Whether the calling thread is in a tokio runtime.
pub fn in_a_runtime() -> bool {
    tokio::runtime::Handle::try_current().is_ok()
}

/// Runs `work`, which blocks, where it holds up no async worker. The error
/// is that it panicked; outside a runtime its panic goes on to the caller.
pub async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    if !in_a_runtime() {
        return Ok(work());
    }
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)
}

/// [`aside`] for at most `patience`, none when that ran out: work still
/// waiting then ends by itself, its answer unheard. Outside a runtime the
/// work is waited for, however long it takes.
pub async fn aside_within<T: Send + 'static>(
    patience: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<io::Result<T>> {
    if !in_a_runtime() {
        return Some(Ok(work()));
    }
    tokio::time::timeout(patience, aside(work)).await.ok()
}

/// Waits `for_`.
pub async fn pause(for_: Duration) {
    match in_a_runtime() {
        true => tokio::time::sleep(for_).await,
        false => std::thread::sleep(for_),
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    /// What `future` answers to one poll with no runtime about.
    fn polled_once<T>(future: impl Future<Output = T>) -> T {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(done) => done,
            Poll::Pending => panic!("it waits for a runtime"),
        }
    }

    #[test]
    fn outside_a_runtime_work_is_done_when_the_poll_returns() {
        let here = std::thread::current().id();
        let ran_on = polled_once(aside(|| std::thread::current().id()));
        assert_eq!(ran_on.unwrap(), here);
        let within = polled_once(aside_within(Duration::ZERO, || 7));
        assert_eq!(within.unwrap().unwrap(), 7);
        polled_once(pause(Duration::from_millis(1)));
    }

    #[tokio::test]
    async fn inside_a_runtime_work_leaves_the_worker_and_can_be_given_up() {
        let here = std::thread::current().id();
        assert_ne!(aside(|| std::thread::current().id()).await.unwrap(), here);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let given_up = aside_within(Duration::from_millis(1), move || held.recv()).await;
        assert!(given_up.is_none());
        drop(release);
    }
}
