//! How long a start from the default branch waits for what `origin` has now,
//! so that agents begin at once and still from work of today.

use std::time::Duration;

/// Most work starts from the default branch, where the last few commits
/// rarely matter: never worth holding a person up for longer.
const WAITS: Duration = Duration::from_secs(3);

/// What a fetch brought counts as the latest for this long.
const FRESH_MS: i64 = 10 * 60 * 1_000;

/// How long to wait for a fetch before starting from what is there; none
/// where the last one, which ended at `fetched_ms`, still serves.
pub fn waits(fetched_ms: Option<i64>, now_ms: i64) -> Option<Duration> {
    let fresh = |at: i64| (0..FRESH_MS).contains(&now_ms.saturating_sub(at));
    (!fetched_ms.is_some_and(fresh)).then_some(WAITS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_waits_a_moment_unless_a_fetch_just_ended() {
        let now = 100 * FRESH_MS;
        assert_eq!(waits(None, now), Some(WAITS));
        assert_eq!(waits(Some(now), now), None);
        assert_eq!(waits(Some(now - FRESH_MS + 1), now), None);
        assert_eq!(waits(Some(now - FRESH_MS), now), Some(WAITS));
        let set_back = waits(Some(now + 1), now);
        assert_eq!(set_back, Some(WAITS), "the clock was set back");
    }
}
