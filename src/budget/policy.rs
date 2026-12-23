//! Which tab gives its memory back next. Pure logic, one step at a time: the caller measures
//! again between steps, because tabs of one site can share a renderer.

/// The parts of a tab the policy looks at.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub id: u64,
    /// Paused (the only tabs that may be touched).
    pub warm: bool,
    pub suspended: bool,
    pub exempt: bool,
    /// Higher means used more recently.
    pub last_used: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Suspend(u64),
    Unload(u64),
}

/// At most this many paused tabs, whatever the budget says.
pub const MAX_WARM: usize = 2;

pub fn over_budget(total_mb: u32, budget_mb: Option<u32>) -> bool {
    budget_mb.is_some_and(|b| total_mb > b)
}

/// The next thing to do while over budget: suspend first, then unload the least recently used.
pub fn next_step(tabs: &[Candidate]) -> Option<Step> {
    let mut warm: Vec<_> = tabs.iter().filter(|t| t.warm && !t.exempt).collect();
    warm.sort_by_key(|t| t.last_used);
    if let Some(t) = warm.iter().find(|t| !t.suspended) {
        return Some(Step::Suspend(t.id));
    }
    warm.first().map(|t| Step::Unload(t.id))
}

/// Paused tabs beyond the cap, least recently used first.
pub fn beyond_cap(tabs: &[Candidate]) -> Vec<u64> {
    let mut warm: Vec<_> = tabs.iter().filter(|t| t.warm && !t.exempt).collect();
    warm.sort_by_key(|t| std::cmp::Reverse(t.last_used));
    warm.iter().skip(MAX_WARM).rev().map(|t| t.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, warm: bool, suspended: bool, exempt: bool) -> Candidate {
        Candidate { id, warm, suspended, exempt, last_used: id }
    }

    #[test]
    fn suspends_then_unloads_oldest_first() {
        let mut v = [t(1, true, true, false), t(2, true, false, false), t(9, false, false, false)];
        assert_eq!(next_step(&v), Some(Step::Suspend(2)));
        v[1].suspended = true;
        assert_eq!(next_step(&v), Some(Step::Unload(1)));
        assert_eq!(next_step(&v[1..]), Some(Step::Unload(2)));
    }

    #[test]
    fn never_touches_live_or_exempt_tabs() {
        assert_eq!(next_step(&[t(1, false, false, false), t(2, true, false, true)]), None);
    }

    #[test]
    fn cap_keeps_the_two_newest() {
        let v = [t(5, true, true, false), t(1, true, true, false), t(3, true, true, false), t(4, true, true, false)];
        assert_eq!(beyond_cap(&v), [1, 3]);
        assert!(beyond_cap(&v[..2]).is_empty());
    }

    #[test]
    fn budget_off_is_never_over() {
        assert!(!over_budget(9000, None));
        assert!(over_budget(601, Some(600)));
        assert!(!over_budget(600, Some(600)));
    }
}
