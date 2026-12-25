//! Shared instrumentation for performance workloads.

use std::io;

pub mod flood;
pub mod phone;
pub mod relay;
pub mod relay_load;
mod report;
pub mod warmer;
pub use os::system::{MemoryMetric, MemorySample};
pub use report::{
    Baselines, DESKTOP_REFERENCE_STATE, Machine, Metric, MetricRun, PerfError, Report, Sample,
    Statistic, Unit, Verdict, Workload,
};

/// Sample a process using the platform-native residency measure promised by
/// the performance report.
pub fn sample_memory(pid: u32) -> io::Result<MemorySample> {
    os::system::process_memory(pid)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sampler_names_and_reads_the_current_process_measure() {
        let sample = super::sample_memory(std::process::id()).expect("sample this process");
        assert!(sample.bytes > 0);
        let expected = match std::env::consts::OS {
            "macos" => "physical footprint",
            "windows" => "private bytes",
            _ => "RSS",
        };
        assert_eq!(sample.name(), expected);
    }

    #[test]
    fn sampler_reads_a_child_process() {
        // Use another copy of this test binary so the sampled process has a
        // deterministic lifetime on every supported host.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "perf::tests::sampler_child_target", "--ignored"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("start sample target");
        let result = super::sample_memory(child.id());
        let _ = child.kill();
        let _ = child.wait();
        let sample = result.expect("sample child process");
        assert!(sample.bytes > 0);
    }

    #[test]
    #[ignore = "spawned only by sampler_reads_a_child_process"]
    fn sampler_child_target() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}
