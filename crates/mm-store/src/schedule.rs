//! Schedule specs: parsing, next-run computation and human text.

use anyhow::{Result, bail};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Timelike, Weekday};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    EveryMinutes(u32),
    Daily { hour: u32, minute: u32 },
    Weekdays { hour: u32, minute: u32 },
    Weekly { weekday: Weekday, hour: u32, minute: u32 },
    Once(DateTime<Local>),
}

const HELP: &str = "try \"every 30m\", \"daily 09:00\", \"weekdays 08:30\", \"mon 10:00\", \"in 20m\" or \"once 2026-12-17 09:00\"";

/// Parse a schedule text, relative forms ("in 20m", "tomorrow 8am") resolve against now.
pub fn parse(s: &str) -> Result<Spec> {
    parse_at(s, Local::now())
}

/// Like [`parse`] with an explicit "now" (deterministic for tests).
pub fn parse_at(s: &str, now: DateTime<Local>) -> Result<Spec> {
    let lower = s.trim().to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let Some(&head) = tokens.first() else {
        bail!("empty schedule; {HELP}");
    };
    let rest = &tokens[1..];
    match head {
        "in" => {
            let mins = parse_duration(rest)?;
            Ok(Spec::Once(now + Duration::minutes(i64::from(mins))))
        }
        "once" => parse_once(rest),
        "tomorrow" | "today" => {
            let (h, m) = parse_time_tokens(rest)?;
            let mut date = now.date_naive();
            if head == "tomorrow" {
                date += Duration::days(1);
            }
            Ok(Spec::Once(local_dt(date, h, m)?))
        }
        "every" => parse_every(rest),
        "daily" => {
            let (hour, minute) = parse_time_tokens(rest)?;
            Ok(Spec::Daily { hour, minute })
        }
        "weekdays" | "weekday" => {
            let (hour, minute) = parse_time_tokens(rest)?;
            Ok(Spec::Weekdays { hour, minute })
        }
        other => {
            if let Some(weekday) = weekday_from(other) {
                let (hour, minute) = parse_time_tokens(rest)?;
                Ok(Spec::Weekly { weekday, hour, minute })
            } else {
                bail!("don't understand schedule \"{}\"; {HELP}", s.trim());
            }
        }
    }
}

fn parse_every(rest: &[&str]) -> Result<Spec> {
    let Some(&first) = rest.first() else {
        bail!("\"every\" needs something after it; {HELP}");
    };
    match first {
        "hour" | "hr" if rest.len() == 1 => Ok(Spec::EveryMinutes(60)),
        "minute" | "min" if rest.len() == 1 => Ok(Spec::EveryMinutes(1)),
        "day" | "daily" => {
            let (hour, minute) = parse_time_tokens(&rest[1..])?;
            Ok(Spec::Daily { hour, minute })
        }
        "weekday" | "weekdays" => {
            let (hour, minute) = parse_time_tokens(&rest[1..])?;
            Ok(Spec::Weekdays { hour, minute })
        }
        f if f.starts_with(|c: char| c.is_ascii_digit()) => Ok(Spec::EveryMinutes(parse_duration(rest)?)),
        f => {
            if let Some(weekday) = weekday_from(f) {
                let (hour, minute) = parse_time_tokens(&rest[1..])?;
                Ok(Spec::Weekly { weekday, hour, minute })
            } else {
                bail!("don't understand \"every {}\"; {HELP}", rest.join(" "));
            }
        }
    }
}

fn parse_once(rest: &[&str]) -> Result<Spec> {
    let Some(&date_tok) = rest.first() else {
        bail!("\"once\" needs a date and time, like \"once 2026-12-17 09:00\"");
    };
    let date = NaiveDate::parse_from_str(date_tok, "%Y-%m-%d")
        .map_err(|_| anyhow::anyhow!("bad date \"{date_tok}\"; use YYYY-MM-DD"))?;
    let (h, m) = parse_time_tokens(&rest[1..])?;
    Ok(Spec::Once(local_dt(date, h, m)?))
}

/// Minutes from tokens like ["30m"], ["2h"], ["15", "minutes"].
fn parse_duration(tokens: &[&str]) -> Result<u32> {
    let joined: String = tokens.concat();
    let digits: String = joined.chars().take_while(char::is_ascii_digit).collect();
    let unit = &joined[digits.len()..];
    if digits.is_empty() {
        bail!("expected a duration like 30m, 2h or 15 minutes");
    }
    let n: u32 = digits.parse().map_err(|_| anyhow::anyhow!("number too large: {digits}"))?;
    let mult: u32 = match unit {
        "" => bail!("missing unit after {n}; use m (minutes), h (hours) or d (days)"),
        "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 1440,
        "s" | "sec" | "secs" | "second" | "seconds" => {
            bail!("minimum interval is 1 minute")
        }
        other => bail!("unknown time unit \"{other}\"; use m, h or d"),
    };
    let mins = n.checked_mul(mult).ok_or_else(|| anyhow::anyhow!("interval too large"))?;
    if mins == 0 {
        bail!("minimum interval is 1 minute");
    }
    Ok(mins)
}

fn parse_time_tokens(tokens: &[&str]) -> Result<(u32, u32)> {
    let tokens = match tokens.first() {
        Some(&"at") => &tokens[1..],
        _ => tokens,
    };
    if tokens.is_empty() {
        bail!("missing time of day, like 9am, 9:30pm or 21:05");
    }
    parse_time(&tokens.concat())
}

/// "9", "9am", "9:30pm", "21:05", "noon", "midnight".
pub fn parse_time(s: &str) -> Result<(u32, u32)> {
    let s = s.trim().to_lowercase();
    match s.as_str() {
        "noon" => return Ok((12, 0)),
        "midnight" => return Ok((0, 0)),
        _ => {}
    }
    let (body, ampm) = if let Some(b) = s.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = s.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (s.as_str(), None)
    };
    let bad = || anyhow::anyhow!("bad time \"{s}\"; use 9, 9am, 9:30pm or 21:05");
    let (h_str, m_str) = match body.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        None => (body, None),
    };
    let mut hour: u32 = h_str.trim().parse().map_err(|_| bad())?;
    let minute: u32 = match m_str {
        Some(m) if m.len() == 2 => m.parse().map_err(|_| bad())?,
        Some(_) => return Err(bad()),
        None => 0,
    };
    if minute > 59 {
        bail!("minutes must be 0-59 in \"{s}\"");
    }
    match ampm {
        Some(pm) => {
            if !(1..=12).contains(&hour) {
                bail!("hour must be 1-12 with am/pm in \"{s}\"");
            }
            hour %= 12;
            if pm {
                hour += 12;
            }
        }
        None => {
            if hour > 23 {
                bail!("hour must be 0-23 in \"{s}\"");
            }
        }
    }
    Ok((hour, minute))
}

fn weekday_from(s: &str) -> Option<Weekday> {
    Some(match s {
        "mon" | "monday" | "mondays" => Weekday::Mon,
        "tue" | "tues" | "tuesday" | "tuesdays" => Weekday::Tue,
        "wed" | "weds" | "wednesday" | "wednesdays" => Weekday::Wed,
        "thu" | "thur" | "thurs" | "thursday" | "thursdays" => Weekday::Thu,
        "fri" | "friday" | "fridays" => Weekday::Fri,
        "sat" | "saturday" | "saturdays" => Weekday::Sat,
        "sun" | "sunday" | "sundays" => Weekday::Sun,
        _ => return None,
    })
}

fn local_dt(date: NaiveDate, h: u32, m: u32) -> Result<DateTime<Local>> {
    let Some(t) = NaiveTime::from_hms_opt(h, m, 0) else {
        bail!("invalid time {h}:{m:02}");
    };
    match Local.from_local_datetime(&date.and_time(t)) {
        chrono::LocalResult::Single(d) => Ok(d),
        chrono::LocalResult::Ambiguous(a, _) => Ok(a),
        chrono::LocalResult::None => bail!("{date} {h}:{m:02} does not exist in the local time zone (clock change)"),
    }
}

/// Local datetime at h:m on date; steps over a DST gap by moving an hour later.
fn at_local(date: NaiveDate, h: u32, m: u32) -> Option<DateTime<Local>> {
    local_dt(date, h, m).ok().or_else(|| local_dt(date, (h + 1) % 24, m).ok())
}

/// Next run strictly after `after`; None for a finished Once.
pub fn next_after(spec: &Spec, after: DateTime<Local>) -> Option<DateTime<Local>> {
    match spec {
        Spec::EveryMinutes(n) => Some(after + Duration::minutes(i64::from(*n))),
        Spec::Once(dt) => (*dt > after).then_some(*dt),
        Spec::Daily { hour, minute } => scan_days(after, *hour, *minute, |_| true),
        Spec::Weekdays { hour, minute } => {
            scan_days(after, *hour, *minute, |w| w.num_days_from_monday() < 5)
        }
        Spec::Weekly { weekday, hour, minute } => {
            scan_days(after, *hour, *minute, |w| w == *weekday)
        }
    }
}

fn scan_days(
    after: DateTime<Local>,
    h: u32,
    m: u32,
    ok: impl Fn(Weekday) -> bool,
) -> Option<DateTime<Local>> {
    let start = after.date_naive();
    (0..=8).find_map(|i| {
        let date = start + Duration::days(i);
        if !ok(date.weekday()) {
            return None;
        }
        at_local(date, h, m).filter(|c| *c > after)
    })
}

fn fmt_time(h: u32, m: u32) -> String {
    let (h12, suffix) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{h12}:{m:02} {suffix}")
}

fn weekday_full(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

fn weekday_short(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "mon",
        Weekday::Tue => "tue",
        Weekday::Wed => "wed",
        Weekday::Thu => "thu",
        Weekday::Fri => "fri",
        Weekday::Sat => "sat",
        Weekday::Sun => "sun",
    }
}

impl Spec {
    /// Stable text that parses back to an equivalent spec (Once loses seconds).
    pub fn canonical(&self) -> String {
        match self {
            Spec::EveryMinutes(n) => format!("every {n}m"),
            Spec::Daily { hour, minute } => format!("daily {hour:02}:{minute:02}"),
            Spec::Weekdays { hour, minute } => format!("weekdays {hour:02}:{minute:02}"),
            Spec::Weekly { weekday, hour, minute } => {
                format!("{} {hour:02}:{minute:02}", weekday_short(*weekday))
            }
            Spec::Once(dt) => dt.format("once %Y-%m-%d %H:%M").to_string(),
        }
    }
}

impl fmt::Display for Spec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Spec::EveryMinutes(1) => write!(f, "Every minute"),
            Spec::EveryMinutes(n) if n % 60 == 0 && *n == 60 => write!(f, "Every hour"),
            Spec::EveryMinutes(n) if n % 60 == 0 => write!(f, "Every {} hours", n / 60),
            Spec::EveryMinutes(n) => write!(f, "Every {n} minutes"),
            Spec::Daily { hour, minute } => write!(f, "Every day at {}", fmt_time(*hour, *minute)),
            Spec::Weekdays { hour, minute } => write!(f, "Weekdays at {}", fmt_time(*hour, *minute)),
            Spec::Weekly { weekday, hour, minute } => {
                write!(f, "{}s at {}", weekday_full(*weekday), fmt_time(*hour, *minute))
            }
            Spec::Once(dt) => write!(
                f,
                "Once on {}, {}",
                dt.format("%a %-d %b"),
                fmt_time(dt.hour(), dt.minute())
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }
    // 2026-12-16 is a Wednesday.
    fn now() -> DateTime<Local> {
        at(2026, 12, 16, 10, 0)
    }
    fn p(s: &str) -> Spec {
        parse_at(s, now()).unwrap()
    }

    #[test]
    fn parses_intervals() {
        assert_eq!(p("every 30m"), Spec::EveryMinutes(30));
        assert_eq!(p("Every 2h"), Spec::EveryMinutes(120));
        assert_eq!(p("every 15 minutes"), Spec::EveryMinutes(15));
        assert_eq!(p("every hour"), Spec::EveryMinutes(60));
        assert_eq!(p("every minute"), Spec::EveryMinutes(1));
        assert_eq!(p("every 1 day"), Spec::EveryMinutes(1440));
    }

    #[test]
    fn parses_daily_and_weekly() {
        assert_eq!(p("daily 09:00"), Spec::Daily { hour: 9, minute: 0 });
        assert_eq!(p("every day at 9am"), Spec::Daily { hour: 9, minute: 0 });
        assert_eq!(p("weekdays 08:30"), Spec::Weekdays { hour: 8, minute: 30 });
        assert_eq!(p("every weekday at 6:45pm"), Spec::Weekdays { hour: 18, minute: 45 });
        assert_eq!(p("mon 10:00"), Spec::Weekly { weekday: Weekday::Mon, hour: 10, minute: 0 });
        assert_eq!(
            p("every monday at 10am"),
            Spec::Weekly { weekday: Weekday::Mon, hour: 10, minute: 0 }
        );
        assert_eq!(
            p("Fridays at 5 pm"),
            Spec::Weekly { weekday: Weekday::Fri, hour: 17, minute: 0 }
        );
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("9").unwrap(), (9, 0));
        assert_eq!(parse_time("9am").unwrap(), (9, 0));
        assert_eq!(parse_time("9:30pm").unwrap(), (21, 30));
        assert_eq!(parse_time("21:05").unwrap(), (21, 5));
        assert_eq!(parse_time("12am").unwrap(), (0, 0));
        assert_eq!(parse_time("12pm").unwrap(), (12, 0));
        assert!(parse_time("25:00").is_err());
        assert!(parse_time("13pm").is_err());
        assert!(parse_time("9:60").is_err());
        assert!(parse_time("abc").is_err());
    }

    #[test]
    fn parses_once_forms() {
        assert_eq!(p("once 2026-12-17 09:00"), Spec::Once(at(2026, 12, 17, 9, 0)));
        assert_eq!(p("in 20m"), Spec::Once(now() + Duration::minutes(20)));
        assert_eq!(p("in 2 hours"), Spec::Once(now() + Duration::hours(2)));
        assert_eq!(p("tomorrow 8am"), Spec::Once(at(2026, 12, 17, 8, 0)));
        assert_eq!(p("tomorrow at 8:15pm"), Spec::Once(at(2026, 12, 17, 20, 15)));
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "   ", "every", "every 0m", "every 30s", "every 30", "daily", "daily 25:00",
            "sometime", "once 2026-13-40 09:00", "once 2026-12-17", "every blue moon"]
        {
            assert!(parse_at(bad, now()).is_err(), "should reject {bad:?}");
        }
        let e = parse_at("every 30s", now()).unwrap_err().to_string();
        assert!(e.contains("1 minute"), "{e}");
    }

    #[test]
    fn next_after_interval_and_once() {
        let n = now();
        assert_eq!(next_after(&Spec::EveryMinutes(30), n), Some(n + Duration::minutes(30)));
        let later = Spec::Once(at(2026, 12, 17, 9, 0));
        assert_eq!(next_after(&later, n), Some(at(2026, 12, 17, 9, 0)));
        assert_eq!(next_after(&later, at(2026, 12, 17, 9, 0)), None);
        assert_eq!(next_after(&Spec::Once(at(2026, 12, 1, 9, 0)), n), None);
    }

    #[test]
    fn next_after_daily() {
        let s = Spec::Daily { hour: 9, minute: 0 };
        assert_eq!(next_after(&s, at(2026, 12, 16, 8, 59)), Some(at(2026, 12, 16, 9, 0)));
        // strictly after
        assert_eq!(next_after(&s, at(2026, 12, 16, 9, 0)), Some(at(2026, 12, 17, 9, 0)));
        // year rollover
        assert_eq!(next_after(&s, at(2026, 12, 31, 9, 30)), Some(at(2027, 1, 1, 9, 0)));
    }

    #[test]
    fn next_after_weekdays_rolls_over_weekend() {
        let s = Spec::Weekdays { hour: 8, minute: 30 };
        // Fri 2026-12-18 after the time -> Mon 21st
        assert_eq!(next_after(&s, at(2026, 12, 18, 9, 0)), Some(at(2026, 12, 21, 8, 30)));
        // Saturday -> Monday
        assert_eq!(next_after(&s, at(2026, 12, 19, 7, 0)), Some(at(2026, 12, 21, 8, 30)));
        // Wed before time -> same day
        assert_eq!(next_after(&s, at(2026, 12, 16, 8, 0)), Some(at(2026, 12, 16, 8, 30)));
    }

    #[test]
    fn next_after_weekly() {
        let mon = Spec::Weekly { weekday: Weekday::Mon, hour: 10, minute: 0 };
        // Wed -> next Monday
        assert_eq!(next_after(&mon, at(2026, 12, 16, 10, 0)), Some(at(2026, 12, 21, 10, 0)));
        // exactly Monday 10:00 -> a week later
        assert_eq!(next_after(&mon, at(2026, 12, 21, 10, 0)), Some(at(2026, 12, 28, 10, 0)));
        // Monday before the time -> same day
        assert_eq!(next_after(&mon, at(2026, 12, 21, 9, 0)), Some(at(2026, 12, 21, 10, 0)));
        // same weekday as today but time already passed -> +7 days, across year end
        let wed = Spec::Weekly { weekday: Weekday::Wed, hour: 9, minute: 0 };
        assert_eq!(next_after(&wed, at(2026, 12, 30, 9, 1)), Some(at(2027, 1, 6, 9, 0)));
    }

    #[test]
    fn display_text() {
        assert_eq!(Spec::EveryMinutes(30).to_string(), "Every 30 minutes");
        assert_eq!(Spec::EveryMinutes(1).to_string(), "Every minute");
        assert_eq!(Spec::EveryMinutes(60).to_string(), "Every hour");
        assert_eq!(Spec::EveryMinutes(120).to_string(), "Every 2 hours");
        assert_eq!(Spec::Daily { hour: 9, minute: 0 }.to_string(), "Every day at 9:00 AM");
        assert_eq!(Spec::Daily { hour: 0, minute: 5 }.to_string(), "Every day at 12:05 AM");
        assert_eq!(Spec::Weekdays { hour: 8, minute: 30 }.to_string(), "Weekdays at 8:30 AM");
        assert_eq!(
            Spec::Weekly { weekday: Weekday::Mon, hour: 10, minute: 0 }.to_string(),
            "Mondays at 10:00 AM"
        );
        assert_eq!(
            Spec::Weekdays { hour: 21, minute: 15 }.to_string(),
            "Weekdays at 9:15 PM"
        );
        assert_eq!(
            Spec::Once(at(2026, 12, 17, 9, 0)).to_string(),
            "Once on Thu 17 Dec, 9:00 AM"
        );
    }

    #[test]
    fn canonical_round_trips() {
        for s in ["every 45m", "daily 09:00", "weekdays 08:30", "mon 10:00", "once 2026-12-17 09:00",
            "every day at 9pm", "every sunday at noon"]
        {
            let spec = p(s);
            assert_eq!(p(&spec.canonical()), spec, "{s}");
        }
    }
}
