//! Daily budget: notices at 50, 80 and 100 percent of `daily_cap_usd`, and a hard pause at 100
//! until the person chooses "Continue anyway" (which holds for the rest of that day).
//!
//! Spend comes from the runs Marsmelo already records (`mm-store`), plus the live cost of the
//! run that is going now. A cap of 0 means no budget.

use crate::Runtime;
use crate::agent::Emit;
use crate::events::Event;
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};

pub const THRESHOLDS: [u8; 3] = [50, 80, 100];
const STATE_KEY: &str = "budget_state";
/// The confirm id used for the "Continue anyway" prompt.
pub const CONTINUE_ID: u32 = 9_000_001;

/// What was already announced today.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Local date, "2026-12-16".
    pub day: String,
    /// Highest threshold announced (0, 50, 80, 100).
    pub notified: u8,
    /// "Continue anyway" was chosen today.
    pub cont: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub cap_usd: f64,
    pub spent_usd: f64,
    pub percent: f64,
    /// Highest threshold reached: 0, 50, 80 or 100.
    pub level: u8,
    /// At or over the cap and not continued: runs wait.
    pub paused: bool,
    pub continued: bool,
}

/// A threshold that was just crossed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub level: u8,
}

pub fn percent(spent: f64, cap: f64) -> f64 {
    if cap <= 0.0 { 0.0 } else { spent / cap * 100.0 }
}

/// Highest of 50, 80, 100 that `spent` has reached (0 when none or no cap).
pub fn level_for(spent: f64, cap: f64) -> u8 {
    if cap <= 0.0 {
        return 0;
    }
    let p = percent(spent, cap) + 1e-9;
    THRESHOLDS.iter().rev().copied().find(|t| p >= *t as f64).unwrap_or(0)
}

/// Move the day's state forward. Returns the new state and a notice if a threshold was crossed.
pub fn advance(state: &State, today: &str, spent: f64, cap: f64) -> (State, Option<Notice>) {
    let mut s = if state.day == today { state.clone() } else { State { day: today.into(), ..Default::default() } };
    let level = level_for(spent, cap);
    let notice = (level > s.notified).then_some(Notice { level });
    if level > s.notified {
        s.notified = level;
    }
    // Spending fell (cap raised, or a new day): the notices can fire again later.
    if level < s.notified && cap > 0.0 {
        s.notified = level;
        s.cont = s.cont && level >= 100;
    }
    (s, notice)
}

pub fn status(spent: f64, cap: f64, state: &State, today: &str) -> Status {
    let cont = state.day == today && state.cont;
    let level = level_for(spent, cap);
    Status { cap_usd: cap, spent_usd: spent, percent: percent(spent, cap), level, paused: cap > 0.0 && level >= 100 && !cont, continued: cap > 0.0 && level >= 100 && cont }
}

pub fn message(level: u8, spent: f64, cap: f64) -> String {
    match level {
        50 => format!("Half of today's budget is used (${spent:.2} of ${cap:.2})."),
        80 => format!("80% of today's budget is used (${spent:.2} of ${cap:.2})."),
        _ => format!("Today's budget of ${cap:.2} is reached. Marsmelo pauses until you choose Continue anyway."),
    }
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn midnight_ts() -> i64 {
    let now = Local::now();
    Local.from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap()).earliest().map(|d| d.timestamp()).unwrap_or(now.timestamp() - 86_400)
}

impl Runtime {
    fn budget_state(&self) -> State {
        self.store.get_setting(STATE_KEY).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save_budget_state(&self, s: &State) {
        if let Ok(j) = serde_json::to_string(s) {
            let _ = self.store.set_setting(STATE_KEY, &j);
        }
    }

    /// Money spent today by finished runs, plus `live` for the run that is going now.
    pub fn spent_today(&self, live: f64) -> f64 {
        self.store.spend_since(midnight_ts()).unwrap_or(0.0) + live
    }

    pub fn budget_status(&self, live: f64) -> Status {
        let cap = self.settings().daily_cap_usd.max(0.0);
        status(self.spent_today(live), cap, &self.budget_state(), &today())
    }

    /// Call after spend changes. Announces a newly crossed threshold (once per day) through `emit`.
    pub fn budget_check(&self, live: f64, emit: &Emit) {
        let cap = self.settings().daily_cap_usd.max(0.0);
        if cap <= 0.0 {
            return;
        }
        let spent = self.spent_today(live);
        let day = today();
        let old = self.budget_state();
        let (new, notice) = advance(&old, &day, spent, cap);
        if new != old {
            self.save_budget_state(&new);
        }
        if let Some(n) = notice {
            let st = status(spent, cap, &new, &day);
            emit(Event::Budget { level: n.level, spent_usd: spent, cap_usd: cap, paused: st.paused, message: message(n.level, spent, cap) });
        }
    }

    /// "Continue anyway": runs may go on for the rest of today.
    pub fn budget_continue(&self) {
        let day = today();
        let mut s = self.budget_state();
        if s.day != day {
            s = State { day, ..Default::default() };
        }
        s.cont = true;
        self.save_budget_state(&s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_at_the_thresholds() {
        assert_eq!(level_for(0.0, 10.0), 0);
        assert_eq!(level_for(4.99, 10.0), 0);
        assert_eq!(level_for(5.0, 10.0), 50);
        assert_eq!(level_for(7.99, 10.0), 50);
        assert_eq!(level_for(8.0, 10.0), 80);
        assert_eq!(level_for(9.99, 10.0), 80);
        assert_eq!(level_for(10.0, 10.0), 100);
        assert_eq!(level_for(25.0, 10.0), 100);
        assert_eq!(level_for(50.0, 0.0), 0, "no cap, no budget");
        assert_eq!(level_for(0.1 + 0.2, 0.6), 50, "floating point does not skip a threshold");
    }

    #[test]
    fn each_notice_fires_once_per_day_and_in_order() {
        let mut st = State::default();
        let mut fired = vec![];
        for spent in [0.5, 2.0, 5.0, 5.5, 7.0, 8.0, 9.0, 10.0, 12.0] {
            let (n, notice) = advance(&st, "2026-12-16", spent, 10.0);
            st = n;
            fired.extend(notice.map(|n| n.level));
        }
        assert_eq!(fired, vec![50, 80, 100]);
        // Jumping past two thresholds at once announces only the highest.
        let (_, n) = advance(&State::default(), "d", 9.0, 10.0);
        assert_eq!(n, Some(Notice { level: 80 }));
    }

    #[test]
    fn a_new_day_starts_clean_and_continue_does_not_carry_over() {
        let st = State { day: "2026-12-16".into(), notified: 100, cont: true };
        let s = status(12.0, 10.0, &st, "2026-12-16");
        assert!(s.continued && !s.paused);
        let s = status(12.0, 10.0, &st, "2026-12-17");
        assert!(s.paused && !s.continued, "yesterday's Continue anyway is gone");
        let (n, notice) = advance(&st, "2026-12-17", 6.0, 10.0);
        assert_eq!((n.notified, n.cont), (50, false));
        assert_eq!(notice, Some(Notice { level: 50 }));
    }

    #[test]
    fn hard_pause_only_at_the_cap() {
        let st = State::default();
        assert!(!status(9.99, 10.0, &st, "d").paused);
        assert!(status(10.0, 10.0, &st, "d").paused);
        assert!(!status(100.0, 0.0, &st, "d").paused, "no cap never pauses");
        assert!((status(2.5, 10.0, &st, "d").percent - 25.0).abs() < 1e-9);
    }

    #[test]
    fn raising_the_cap_re_arms_the_notices() {
        let st = State { day: "d".into(), notified: 100, cont: false };
        let (n, notice) = advance(&st, "d", 10.0, 20.0);
        assert_eq!(n.notified, 50);
        assert_eq!(notice, None);
        let (_, notice) = advance(&n, "d", 16.0, 20.0);
        assert_eq!(notice, Some(Notice { level: 80 }));
    }

    #[test]
    fn the_runtime_emits_notices_from_stored_spend() {
        use std::sync::{Arc, Mutex};
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.daily_cap_usd = 1.0;
        rt.save_settings(&s).unwrap();
        let seen: Arc<Mutex<Vec<(u8, bool)>>> = Default::default();
        let sink = seen.clone();
        let emit: Emit = Arc::new(move |e| {
            if let Event::Budget { level, paused, .. } = e {
                sink.lock().unwrap().push((level, paused));
            }
        });
        let id = rt.store.start_run(None, "t", "p", "m").unwrap();
        rt.store.finish_run(id, "done", "", 1, 0.55, 1, 1).unwrap();
        rt.budget_check(0.0, &emit);
        rt.budget_check(0.0, &emit);
        rt.budget_check(0.30, &emit);
        rt.budget_check(0.50, &emit);
        assert_eq!(*seen.lock().unwrap(), vec![(50, false), (80, false), (100, true)]);
        assert!(rt.budget_status(0.5).paused);
        rt.budget_continue();
        assert!(!rt.budget_status(0.5).paused);
        assert!(rt.budget_status(0.5).continued);
    }
}
