//! "Every morning at 9, summarise my unread mail": a typed or spoken request that is a routine, not a
//! task for now. Read here without a model, so nothing on a screen or in a mail can ever make one.
//! Only requests that open with the time count. "Add a standup every day at 9 to my calendar" is a task.

use crate::agent::{Emit, Outcome};
use crate::events::{Event, RunStatus};
use crate::{Reservation, RunOrigin, Runtime};
use anyhow::Result;
use mm_store::schedule;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    /// Text for `schedule::parse`, like "every day at 9:00".
    pub spec: String,
    pub task: String,
}

const DAYS: [&str; 14] = [
    "monday", "mondays", "tuesday", "tuesdays", "wednesday", "wednesdays", "thursday", "thursdays", "friday", "fridays", "saturday", "saturdays",
    "sunday", "sundays",
];
const UNITS: [&str; 12] = ["minutes", "minute", "mins", "min", "m", "hours", "hour", "hrs", "hr", "h", "days", "day"];
/// "Every day at 9 I take my pills" tells a fact. It does not ask for one of our routines.
const NOT_A_TASK: [&str; 13] = ["i", "i'm", "i've", "we", "he", "she", "they", "it", "there", "my", "the", "and", "or"];

/// A word at the start of `s` without what surrounds it, whether a comma or colon follows, and the rest.
fn word(s: &str) -> Option<(String, bool, &str)> {
    let s = s.trim_start();
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    let raw = &s[..end];
    let w = raw.trim_end_matches([',', ':', ';']);
    Some((w.to_lowercase().replace('’', "'"), w.len() < raw.len(), &s[end..]))
}

/// "am" / "a.m." / "pm" / "p.m.".
fn half(w: &str) -> Option<&'static str> {
    match w.replace('.', "").as_str() {
        "am" => Some("am"),
        "pm" => Some("pm"),
        _ => None,
    }
}

pub fn parse(text: &str) -> Option<Routine> {
    let mut rest = text.trim();
    if rest.chars().count() > 1000 {
        return None;
    }
    for polite in ["please ", "hey marsmelo, ", "hey marsmelo ", "marsmelo, "] {
        if rest.get(..polite.len()).is_some_and(|h| h.eq_ignore_ascii_case(polite)) {
            rest = rest[polite.len()..].trim_start();
        }
    }
    let (first, mut comma, mut rest) = word(rest)?;
    let day; // what `schedule::parse` calls the day part
    let mut part = String::new(); // morning, afternoon, evening, night
    match first.as_str() {
        "daily" => day = "every day".to_string(),
        "weekdays" => day = "weekdays".to_string(),
        "on" | "every" | "each" => {
            let (w, c, r) = word(rest)?;
            (comma, rest) = (c, r);
            if first == "on" && w != "weekdays" {
                return None;
            }
            day = match w.as_str() {
                "day" => "every day".into(),
                "morning" | "afternoon" | "evening" | "night" => {
                    part = w;
                    "every day".into()
                }
                "weekday" | "weekdays" => "weekdays".into(),
                d if DAYS.contains(&d) => format!("every {d}"),
                "hour" => return interval("1", "hour", rest),
                n if n.starts_with(|c: char| c.is_ascii_digit()) => {
                    if n.bytes().all(|b| b.is_ascii_digit()) {
                        let (unit, _, r) = word(rest)?;
                        return interval(n, &unit, r);
                    }
                    let cut = n.find(|c: char| !c.is_ascii_digit())?;
                    return interval(&n[..cut], &n[cut..], rest);
                }
                _ => return None,
            };
        }
        _ => return None,
    }
    // "every monday morning"
    if part.is_empty()
        && !comma
        && let Some((w, c, r)) = word(rest)
        && ["morning", "afternoon", "evening", "night"].contains(&w.as_str())
    {
        (part, comma, rest) = (w, c, r);
    }
    let usual = match part.as_str() {
        "afternoon" => "14:00",
        "evening" => "18:00",
        "night" => "21:00",
        _ => "9:00",
    };
    let time = if comma {
        usual.to_string() // "every morning, read me the news"
    } else {
        let (mut w, _, mut r) = word(rest)?;
        let at = w == "at";
        if at {
            (w, _, r) = word(r)?;
        }
        // "every morning 9 people arrive" has no time in it.
        let clock = w.contains(':') || half(w.trim_start_matches(|c: char| c.is_ascii_digit())).is_some();
        let mut time = w.replace(".", "");
        let next = word(r);
        if let Some((n, _, after)) = &next
            && let Some(h) = half(n)
            && w.ends_with(|c: char| c.is_ascii_digit())
        {
            time.push_str(h);
            r = after;
        } else if !at && !clock {
            return None;
        }
        if let Some((n, _, after)) = word(r)
            && (n == "o'clock" || n == "oclock")
        {
            r = after;
        }
        rest = r;
        let (h, m) = schedule::parse_time(&time).ok()?;
        // "every evening at 7" is 19:00.
        let named = time.ends_with("am") || time.ends_with("pm") || time == "noon" || time == "midnight";
        let later = !named && (1..12).contains(&h) && ["afternoon", "evening", "night"].contains(&part.as_str());
        // One, two and three at night are after midnight.
        let h = if later && !(part == "night" && h < 5) { h + 12 } else { h };
        format!("{h}:{m:02}")
    };
    done(format!("{day} at {time}"), rest)
}

fn interval(n: &str, unit: &str, rest: &str) -> Option<Routine> {
    UNITS.contains(&unit).then_some(())?;
    done(format!("every {n} {unit}"), rest)
}

fn done(spec: String, task: &str) -> Option<Routine> {
    schedule::parse(&spec).ok()?;
    let task = task.trim_start_matches([',', ':', ';', ' ']).trim();
    let (first, ..) = word(task)?;
    if NOT_A_TASK.contains(&first.as_str()) || task.ends_with('?') || !first.starts_with(char::is_alphabetic) {
        return None;
    }
    Some(Routine { spec, task: task.to_string() })
}

/// A short name for the Routines page: the task's first words, with a capital.
fn name_of(task: &str) -> String {
    let mut name = String::new();
    for w in task.trim_end_matches(['.', '!']).split_whitespace() {
        if !name.is_empty() && name.chars().count() + w.chars().count() > 40 {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(w);
    }
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().chain(c.take(59)).collect()).unwrap_or_default()
}

impl Runtime {
    /// Only for the person at this computer. A phone, another agent or a routine cannot leave one behind.
    pub(crate) fn plan_routine(&self, origin: RunOrigin, text: &str) -> Option<Routine> {
        matches!(origin, RunOrigin::Local | RunOrigin::Webview).then(|| parse(text)).flatten()
    }

    fn add_routine(&self, r: &Routine) -> Result<String> {
        let wanted = schedule::parse(&r.spec)?;
        let there = self.store.list_schedules()?.into_iter().find(|s| s.enabled && s.task == r.task && schedule::parse(&s.spec).is_ok_and(|x| x == wanted));
        Ok(match there {
            Some(s) => format!("That routine is already on: {}. Change it in Routines.", lower_first(&s.human)),
            None => {
                let s = self.store.add_schedule(&name_of(&r.task), &r.task, &r.spec)?;
                format!("Added a routine: {}, {}. Change or stop it in Routines.", lower_first(&s.human), r.task.trim_end_matches(['.', '!']))
            }
        })
    }

    /// Save the routine as a tiny run: events, stored run, chat messages. Nothing of the task runs now.
    pub(crate) async fn run_routine_command(
        self: &Arc<Self>,
        reservation: Reservation,
        r: Routine,
        origin: RunOrigin,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
    ) -> Result<Outcome> {
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _ = self.store.set_run_origin(run_id, origin.as_str());
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        let (status, summary) = if self.settings().practice {
            (RunStatus::Done, "Practice mode: this would add a routine. Nothing was saved.".to_string())
        } else {
            match self.add_routine(&r) {
                Ok(s) => (RunStatus::Done, s),
                Err(e) => (RunStatus::Failed, format!("Could not add the routine: {e:#}")),
            }
        };
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": status, "steps": 0, "cost_usd": 0.0, "ms": 0, "instant": "routine"});
            let _ = self.store.add_message(c, "assistant", &summary, Some(&meta));
        }
        let _ = self.store.finish_run(run_id, status.as_str(), &summary, 0, 0.0, 0, 0);
        emit(Event::Finished { run_id, status, summary: summary.clone(), steps: 0, cost_usd: 0.0, ms: 0 });
        Ok(Outcome { status, summary, steps: 0, usage: Default::default() })
    }
}

/// "Every day at 9:00 AM" in the middle of a sentence. Day names keep their capital.
fn lower_first(s: &str) -> String {
    match s.strip_prefix("Every ").or_else(|| s.strip_prefix("Weekdays ")) {
        Some(_) => s[..1].to_lowercase() + &s[1..],
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(text: &str, spec: &str, task: &str) {
        assert_eq!(parse(text), Some(Routine { spec: spec.into(), task: task.into() }), "{text}");
    }

    #[test]
    fn the_sentence_from_the_readme_is_a_routine() {
        is("Every morning at 9, summarise my unread mail", "every day at 9:00", "summarise my unread mail");
    }

    #[test]
    fn the_ways_people_say_when() {
        is("every morning at 9 open Mail", "every day at 9:00", "open Mail");
        is("Please every day at 5 pm, close Slack", "every day at 17:00", "close Slack");
        is("daily at 21:05: back up my notes", "every day at 21:05", "back up my notes");
        is("every evening at 7 play jazz", "every day at 19:00", "play jazz");
        is("every night at 1 empty the bin", "every day at 1:00", "empty the bin");
        is("each morning 8:30am read me the news", "every day at 8:30", "read me the news");
        is("on weekdays at 9 a.m., open Calendar", "weekdays at 9:00", "open Calendar");
        is("every weekday at 6 o'clock open Terminal", "weekdays at 6:00", "open Terminal");
        is("Every Monday morning at 10, write the weekly report", "every monday at 10:00", "write the weekly report");
        is("every friday at noon send the invoice", "every friday at 12:00", "send the invoice");
        is("every 2 hours, check my downloads", "every 2 hours", "check my downloads");
        is("every 30m check the build", "every 30 m", "check the build");
        is("every hour remind me to stretch", "every 1 hour", "remind me to stretch");
        is("every morning, read me the news", "every day at 9:00", "read me the news");
        is("every monday evening, tidy the desktop", "every monday at 18:00", "tidy the desktop");
    }

    #[test]
    fn a_task_for_now_stays_a_task() {
        for t in [
            "add a standup every day at 9 to my calendar",
            "every morning my mac is slow",
            "every day at 9 I take my pills, put it in my calendar",
            "every morning 9 people arrive",
            "every monday and thursday at 9, open Mail",
            "every file in Downloads, move to the bin",
            "every day at 9",
            "every morning",
            "every hour",
            "every 2 people get a cookie",
            "every day at 25, open Mail",
            "every day at 9, what is on my calendar?",
            "on monday at 9 open Mail",
            "open Mail",
            "",
        ] {
            assert_eq!(parse(t), None, "{t}");
        }
    }

    fn quiet() -> Emit {
        Arc::new(|_| {})
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_is_saved_once_and_nothing_runs_now() {
        let rt = Runtime::open_in_memory().unwrap();
        let ask = "Every morning at 9, summarise my unread mail";
        let out = rt.run_task(ask, None, quiet()).await.unwrap();
        assert_eq!(out.status, RunStatus::Done);
        assert_eq!(out.summary, "Added a routine: every day at 9:00 AM, summarise my unread mail. Change or stop it in Routines.");
        assert_eq!(out.steps, 0);
        let again = rt.run_task(ask, None, quiet()).await.unwrap();
        assert!(again.summary.contains("already on"), "{}", again.summary);
        let all = rt.store.list_schedules().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].name.as_str(), all[0].task.as_str()), ("Summarise my unread mail", "summarise my unread mail"));
        assert!(all[0].enabled && all[0].next_run.is_some());
    }

    #[test]
    fn nobody_else_can_leave_a_routine_behind() {
        let rt = Runtime::open_in_memory().unwrap();
        let ask = "every day at 9, open Mail";
        assert!(rt.plan_routine(RunOrigin::Local, ask).is_some());
        assert!(rt.plan_routine(RunOrigin::Webview, ask).is_some());
        for o in [RunOrigin::Phone, RunOrigin::Telegram, RunOrigin::Mcp, RunOrigin::Scheduled] {
            assert_eq!(rt.plan_routine(o, ask), None);
        }
    }
}
