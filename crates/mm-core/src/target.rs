//! Which app Background mode works in: the app in front when a task starts, or the app the task
//! opened last. Kept free of system calls (they come in through [`Probe`]) so it runs in tests.

use anyhow::Result;
use std::time::{Duration, Instant};

/// How long a just-opened app may take to appear before we fall back to the app in front.
pub(crate) const OPEN_WAIT: Duration = Duration::from_secs(4);
/// "open Notes" spoken early, then "and type hello" as the rest of the same sentence: the second
/// run may still count on the app the first one opened, for this long.
const CARRY: Duration = Duration::from_millis(2500);

/// What the system knows about running apps.
pub(crate) trait Probe {
    fn alive(&self, pid: i32) -> bool;
    /// Process id of a running app by name or bundle id.
    fn find(&self, name: &str) -> Option<i32>;
    /// The app the person is in (never Marsmelo itself).
    fn front(&self) -> Result<i32>;
}

struct Picked {
    pid: i32,
    /// The app the person was in when this one was picked.
    front: Option<i32>,
}

#[derive(Default)]
pub(crate) struct WorkTarget {
    picked: Option<Picked>,
    opening: Option<(String, Instant)>,
}

/// Where an app we just opened has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// It is in front.
    Ready,
    /// It runs, but something else is still in front.
    Behind,
    /// No running app has that name (not started yet, or it goes by another name).
    Unknown,
}

pub(crate) fn opened_state(name: &str, p: &dyn Probe) -> Opened {
    match p.find(name) {
        None => Opened::Unknown,
        Some(pid) if p.front().is_ok_and(|f| f == pid) => Opened::Ready,
        Some(_) => Opened::Behind,
    }
}

impl WorkTarget {
    /// A new task: work in the app the person is in now, not the one the last task used.
    pub fn begin(&mut self, now: Instant) {
        self.picked = None;
        if self.opening.as_ref().is_some_and(|(_, at)| now.duration_since(*at) > CARRY) {
            self.opening = None;
        }
    }

    pub fn clear(&mut self) {
        *self = WorkTarget::default();
    }

    /// The task told the system to open `name`: that is where the next steps go.
    pub fn opening(&mut self, name: &str, now: Instant) {
        self.picked = None;
        self.opening = Some((name.to_string(), now));
    }

    pub fn just_opened(&self) -> Option<String> {
        self.opening.as_ref().map(|(n, _)| n.clone())
    }

    pub fn pick(&mut self, pid: i32, p: &dyn Probe) {
        self.opening = None;
        self.picked = Some(Picked { pid, front: p.front().ok() });
    }

    /// The person switched apps themselves since the target was picked: go with them.
    /// An app the task opened behind the scenes stays the target while they stay where they were.
    pub fn follow(&mut self, p: &dyn Probe) {
        let Some(t) = &mut self.picked else { return };
        let Ok(front) = p.front() else { return };
        if front == t.pid || t.front.is_none() {
            t.front = Some(front);
        } else if t.front != Some(front) {
            self.picked = None;
        }
    }

    /// [`current`](Self::current) for a bot, which never falls back to the app the person is in.
    pub fn chosen(&mut self, now: Instant, p: &dyn Probe) -> Result<Option<i32>> {
        if self.picked.as_ref().is_some_and(|t| p.alive(t.pid)) || self.opening.as_ref().is_some_and(|(_, at)| now.duration_since(*at) < OPEN_WAIT) {
            return self.current(now, p);
        }
        self.clear();
        anyhow::bail!("no app is open for this task yet: open the one you need with open_app")
    }

    /// The app to act in. `Ok(None)`: the app that was just opened is still starting, ask again shortly.
    pub fn current(&mut self, now: Instant, p: &dyn Probe) -> Result<Option<i32>> {
        if let Some(t) = &self.picked
            && p.alive(t.pid)
        {
            return Ok(Some(t.pid));
        }
        if let Some((name, at)) = self.opening.clone() {
            if let Some(pid) = p.find(&name).filter(|x| p.alive(*x)) {
                self.pick(pid, p);
                return Ok(Some(pid));
            }
            if now.duration_since(at) < OPEN_WAIT {
                return Ok(None);
            }
            self.opening = None;
        }
        let pid = p.front()?;
        self.picked = Some(Picked { pid, front: Some(pid) });
        Ok(Some(pid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const MAIL: i32 = 10;
    const NOTES: i32 = 20;
    const SAFARI: i32 = 30;

    struct Fake {
        front: RefCell<i32>,
        running: RefCell<HashMap<&'static str, i32>>,
    }
    impl Fake {
        fn new(front: i32) -> Fake {
            Fake { front: RefCell::new(front), running: RefCell::new([("Mail", MAIL), ("Safari", SAFARI)].into()) }
        }
        fn go(&self, pid: i32) {
            *self.front.borrow_mut() = pid;
        }
    }
    impl Probe for Fake {
        fn alive(&self, pid: i32) -> bool {
            self.running.borrow().values().any(|p| *p == pid)
        }
        fn find(&self, name: &str) -> Option<i32> {
            self.running.borrow().get(name).copied()
        }
        fn front(&self) -> Result<i32> {
            Ok(*self.front.borrow())
        }
    }

    #[test]
    fn a_new_task_works_in_the_app_the_person_is_in_now() {
        let (sys, t0) = (Fake::new(MAIL), Instant::now());
        let mut t = WorkTarget::default();
        t.begin(t0);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
        // During the task the person looks elsewhere: Background mode stays where it works.
        sys.go(SAFARI);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
        // The next task is about what is in front now.
        t.begin(t0);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(SAFARI));
    }

    #[test]
    fn steps_after_open_go_to_the_opened_app_not_the_old_one() {
        let (sys, t0) = (Fake::new(MAIL), Instant::now());
        let mut t = WorkTarget::default();
        // The safety check before "open Notes" already picked Mail.
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
        t.opening("Notes", t0);
        // Notes takes a moment: wait, never fall back to Mail.
        assert_eq!(t.current(t0 + Duration::from_millis(500), &sys).unwrap(), None);
        sys.running.borrow_mut().insert("Notes", NOTES);
        assert_eq!(t.current(t0 + Duration::from_millis(900), &sys).unwrap(), Some(NOTES));
        // It never shows up under that name: the front app, after the wait.
        t.opening("Nots", t0);
        assert_eq!(t.current(t0 + OPEN_WAIT, &sys).unwrap(), Some(MAIL));
    }

    #[test]
    fn the_rest_of_an_early_sentence_keeps_the_app_it_opened() {
        let (sys, t0) = (Fake::new(MAIL), Instant::now());
        let mut t = WorkTarget::default();
        t.opening("Notes", t0);
        sys.running.borrow_mut().insert("Notes", NOTES);
        t.begin(t0 + Duration::from_millis(900));
        assert_eq!(t.current(t0 + Duration::from_millis(900), &sys).unwrap(), Some(NOTES));
        // Much later it is a new request.
        t.opening("Notes", t0);
        t.begin(t0 + Duration::from_secs(20));
        assert_eq!(t.current(t0 + Duration::from_secs(20), &sys).unwrap(), Some(MAIL));
    }

    #[test]
    fn on_a_call_it_follows_the_person_but_keeps_an_app_it_opened_quietly() {
        let (sys, t0) = (Fake::new(MAIL), Instant::now());
        let mut t = WorkTarget::default();
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
        sys.go(SAFARI);
        t.follow(&sys);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(SAFARI));
        // Opened behind the scenes, the person has not moved.
        sys.running.borrow_mut().insert("Notes", NOTES);
        t.pick(NOTES, &sys);
        t.follow(&sys);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(NOTES));
        // They click into it, then away: now it follows.
        sys.go(NOTES);
        t.follow(&sys);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(NOTES));
        sys.go(MAIL);
        t.follow(&sys);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
    }

    #[test]
    fn a_quit_app_is_never_kept() {
        let (sys, t0) = (Fake::new(MAIL), Instant::now());
        let mut t = WorkTarget::default();
        assert_eq!(t.current(t0, &sys).unwrap(), Some(MAIL));
        sys.running.borrow_mut().remove("Mail");
        sys.go(SAFARI);
        assert_eq!(t.current(t0, &sys).unwrap(), Some(SAFARI));
    }

    #[test]
    fn opened_state_tells_ready_from_behind() {
        let sys = Fake::new(MAIL);
        assert_eq!(opened_state("Notes", &sys), Opened::Unknown);
        assert_eq!(opened_state("Safari", &sys), Opened::Behind);
        sys.go(SAFARI);
        assert_eq!(opened_state("Safari", &sys), Opened::Ready);
    }
}
