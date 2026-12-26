//! How many sandboxes an agent and its subagents may have awake.

/// The most awake at a time for one agent and its subagents together. A
/// person may have more: it holds an agent that starts them in a loop.
pub const AWAKE: usize = 5;

/// How one of an agent's sandboxes stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Asleep,
    /// Up, with nothing to do: it would sleep by itself before long.
    Idle,
    /// At work, in use, or on its way up.
    AtWork,
}

/// Whether one more may be up beside `others`: which of those with nothing
/// to do are to sleep now for it, or none where too many are at work.
pub fn room<T: Copy>(others: &[(T, Is)]) -> Option<Vec<T>> {
    let up = others.iter().filter(|(_, is)| *is != Is::Asleep).count();
    let idle = others.iter().filter(|(_, is)| *is == Is::Idle);
    let too_many = (up + 1).saturating_sub(AWAKE);
    let sleep: Vec<T> = idle.map(|(one, _)| *one).take(too_many).collect();
    (sleep.len() == too_many).then_some(sleep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sixth_is_up_only_once_another_has_nothing_to_do() {
        let of = |asleep, idle, at_work| {
            let mut each = vec![Is::Asleep; asleep];
            each.extend(vec![Is::Idle; idle]);
            each.extend(vec![Is::AtWork; at_work]);
            let each: Vec<_> = each.into_iter().enumerate().collect();
            room(&each).map(|sleep| sleep.len())
        };
        assert_eq!(of(9, 0, 4), Some(0));
        assert_eq!(of(0, 4, 0), Some(0));
        assert_eq!(of(9, 0, 5), None);
        assert_eq!(of(0, 1, 4), Some(1));
        assert_eq!(of(0, 1, 5), None, "one more than five are up already");
        assert_eq!(of(0, 3, 4), Some(3));
    }
}
