//! The wait a watcher makes on the wake descriptor and the stop latch.

use std::io::Write as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use super::StopLatch;

#[test]
fn a_ring_wakes_the_wait_and_a_stop_ends_it() {
    let (wake_reader, mut wake_writer) = UnixStream::pair().expect("wake pipe");
    wake_reader.set_nonblocking(true).expect("nonblocking");
    let latch = Arc::new(StopLatch::new().expect("stop latch"));

    assert_eq!(latch.wait(wake_reader.as_raw_fd(), 0), 0);
    wake_writer.write_all(&[1]).expect("ring");
    assert_eq!(latch.wait(wake_reader.as_raw_fd(), 5_000), 1);

    let (ended, end) = std::sync::mpsc::channel();
    let watched = Arc::clone(&latch);
    let fd = wake_reader.as_raw_fd();
    let watcher = std::thread::spawn(move || {
        // Drain the ring first so wait blocks until the latch fires.
        let mut buf = [0u8; 8];
        let _ = std::io::Read::read(&mut &wake_reader, &mut buf);
        let ready = watched.wait(fd, -1);
        let _ = ended.send(ready);
    });
    std::thread::sleep(Duration::from_millis(20));
    latch.set();
    assert_eq!(
        end.recv_timeout(Duration::from_secs(5)),
        Ok(-1),
        "the stop latch ends the wait"
    );
    watcher.join().expect("watcher");
    assert_eq!(latch.wait(fd, 0), -1);
}

#[test]
fn a_set_latch_always_returns_stopped() {
    let (wake_reader, mut wake_writer) = UnixStream::pair().expect("wake pipe");
    let latch = StopLatch::new().expect("stop latch");
    wake_writer.write_all(&[1]).expect("ring");
    latch.set();
    assert_eq!(latch.wait(wake_reader.as_raw_fd(), -1), -1);
    assert_eq!(latch.wait(-1, -1), -1);
}
