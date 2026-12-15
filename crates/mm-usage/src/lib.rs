//! AI usage and credits report, built from local files only
//! (plus one optional OpenRouter call).

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DAY: i64 = 86_400;
const MAX_AGE_DAYS: i64 = 8;
const MAX_LINE: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageReport {
    pub generated_at: i64,
    pub windows: Vec<LimitWindow>,
    pub tokens: Vec<TokenTotal>,
    pub activity: Vec<Activity>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimitWindow {
    pub provider: String,
    pub label: String,
    pub used_percent: f64,
    pub window_minutes: Option<u32>,
    pub resets_at: Option<i64>,
    pub observed_at: i64,
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenTotal {
    pub provider: String,
    pub period: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub sessions: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Activity {
    pub provider: String,
    pub period: String,
    pub sessions: u32,
    pub last_active: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenRouterCredits {
    pub total_credits: f64,
    pub total_usage: f64,
    pub remaining: f64,
}

/// Collect the local usage report. Never panics; missing sources add a note.
pub fn collect_local(home: &Path) -> UsageReport {
    collect_at(home, chrono::Utc::now().timestamp())
}

fn collect_at(home: &Path, now: i64) -> UsageReport {
    let mut r = UsageReport { generated_at: now, ..Default::default() };
    let today_start = Local
        .timestamp_opt(now, 0)
        .single()
        .and_then(|d| d.date_naive().and_hms_opt(0, 0, 0))
        .and_then(|n| Local.from_local_datetime(&n).earliest())
        .map(|d| d.timestamp())
        .unwrap_or(now - now.rem_euclid(DAY));
    let p = Periods { now, today_start, week_start: now - 7 * DAY };
    claude_limits(home, now, &mut r);
    codex(home, &p, &mut r);
    claude_code(home, &p, &mut r);
    cursor(home, &p, &mut r);
    r
}

struct Periods {
    now: i64,
    today_start: i64,
    week_start: i64,
}

#[derive(Default, Clone, Copy)]
struct Sums {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

impl Sums {
    fn add(&mut self, o: &Sums) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }
}

/// Per-period accumulator: index 0 = today, 1 = 7 days.
#[derive(Default)]
struct Acc {
    sums: [Sums; 2],
    files: [HashSet<usize>; 2],
}

impl Acc {
    fn add(&mut self, p: &Periods, ts: i64, file: usize, s: &Sums) {
        if ts >= p.week_start {
            self.sums[1].add(s);
            self.files[1].insert(file);
        }
        if ts >= p.today_start {
            self.sums[0].add(s);
            self.files[0].insert(file);
        }
    }

    fn push(&self, provider: &str, out: &mut Vec<TokenTotal>) {
        for (i, period) in ["today", "7 days"].iter().enumerate() {
            let s = &self.sums[i];
            out.push(TokenTotal {
                provider: provider.into(),
                period: (*period).into(),
                input: s.input,
                output: s.output,
                cache_read: s.cache_read,
                cache_write: s.cache_write,
                sessions: self.files[i].len() as u32,
            });
        }
    }
}

fn mtime_secs(path: &Path) -> Option<i64> {
    let m = fs::metadata(path).ok()?.modified().ok()?;
    Some(match m.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    })
}

/// Recursively list files with `ext` modified after `min_mtime`, up to `depth` levels.
fn recent_files(dir: &Path, ext: &str, min_mtime: i64, depth: u32, out: &mut Vec<(PathBuf, i64)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth > 0 {
                recent_files(&path, ext, min_mtime, depth - 1, out);
            }
        } else if ft.is_file()
            && path.extension().and_then(|x| x.to_str()) == Some(ext)
            && let Some(m) = mtime_secs(&path)
            && m >= min_mtime
        {
            out.push((path, m));
        }
    }
}

/// Call `f` for each line (<= 2 MB) of the file.
fn for_each_line(path: &Path, mut f: impl FnMut(&[u8])) {
    let Ok(file) = fs::File::open(path) else { return };
    let mut rd = BufReader::with_capacity(256 * 1024, file);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match rd.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if buf.len() <= MAX_LINE {
                    f(&buf);
                }
            }
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn u(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn parse_ts(v: Option<&Value>) -> Option<i64> {
    let s = v?.as_str()?;
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp())
}

// ---------- 1. Claude desktop app plan limits ----------

fn claude_limits(home: &Path, now: i64, r: &mut UsageReport) {
    let path = home.join("Library/Application Support/Claude/plan-usage-history.json");
    let Ok(text) = fs::read_to_string(&path) else {
        r.notes.push("Claude app plan usage not found".into());
        return;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        r.notes.push("Claude app plan usage could not be parsed".into());
        return;
    };
    let latest = v
        .get("samples")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().filter(|s| s.get("t").and_then(Value::as_i64).is_some()).max_by_key(|s| s["t"].as_i64()));
    let Some(s) = latest else {
        r.notes.push("Claude app plan usage has no samples".into());
        return;
    };
    let t = s["t"].as_i64().unwrap_or(0) / 1000;
    if now - t > 7 * DAY {
        r.notes.push("Claude app plan usage is older than 7 days".into());
        return;
    }
    let u = s.get("u").filter(|u| u.is_object()).unwrap_or(s);
    let mut add = |key: &str, label: &str, mins: u32, max_age: i64| {
        if now - t > max_age {
            return;
        }
        if let Some(p) = u.get(key).and_then(Value::as_f64) {
            r.windows.push(LimitWindow {
                provider: "claude".into(),
                label: label.into(),
                used_percent: p.clamp(0.0, 100.0),
                window_minutes: Some(mins),
                resets_at: None,
                observed_at: t,
                source: "Claude app".into(),
            });
        }
    };
    add("fh", "5-hour", 300, 5 * 3600);
    add("sd", "Weekly", 10080, 7 * DAY);
    add("so", "Weekly (Opus)", 10080, 7 * DAY);
    add("sn", "Weekly (Sonnet)", 10080, 7 * DAY);
}

// ---------- 2. Codex CLI ----------

fn find_key<'a>(v: &'a Value, key: &str, depth: u32) -> Option<&'a Value> {
    if depth > 6 {
        return None;
    }
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) {
                return Some(x);
            }
            m.values().find_map(|x| find_key(x, key, depth + 1))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key, depth + 1)),
        _ => None,
    }
}

fn codex_usage_sums(u: &Value) -> Sums {
    let cached = u64_of(u, "cached_input_tokens");
    Sums {
        input: u64_of(u, "input_tokens").saturating_sub(cached),
        output: u64_of(u, "output_tokens"),
        cache_read: cached,
        cache_write: u64_of(u, "cache_write_input_tokens"),
    }
}

fn u64_of(v: &Value, k: &str) -> u64 {
    u(v, k)
}

fn codex(home: &Path, p: &Periods, r: &mut UsageReport) {
    let dir = home.join(".codex/sessions");
    if !dir.is_dir() {
        r.notes.push("Codex CLI logs not found".into());
        return;
    }
    let mut files = Vec::new();
    recent_files(&dir, "jsonl", p.now - MAX_AGE_DAYS * DAY, 5, &mut files);
    files.sort_by_key(|f| f.1);
    let mut acc = Acc::default();
    let mut newest_limits: Option<(Value, i64)> = None;
    for (idx, (path, mtime)) in files.iter().enumerate() {
        let mut last_total: Option<u64> = None;
        let mut max_total: Option<(u64, Sums)> = None;
        let mut had_last = false;
        let mut file_limits: Option<(Value, i64)> = None;
        for_each_line(path, |line| {
            let has_rl = contains(line, b"\"rate_limits\"");
            let has_tok = contains(line, b"token_usage");
            if !has_rl && !has_tok {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            let ts = parse_ts(v.get("timestamp")).unwrap_or(*mtime);
            if has_rl
                && let Some(rl) = find_key(&v, "rate_limits", 0)
                && rl.is_object()
            {
                file_limits = Some((rl.clone(), ts));
            }
            if has_tok && let Some(info) = find_key(&v, "info", 0).filter(|i| i.is_object()) {
                let total = info.get("total_token_usage");
                let tt = total.map(|t| u(t, "total_tokens")).unwrap_or(0);
                if last_total == Some(tt) && tt > 0 {
                    return; // repeated event
                }
                last_total = Some(tt);
                if let Some(l) = info.get("last_token_usage").filter(|l| l.is_object()) {
                    had_last = true;
                    acc.add(p, ts, idx, &codex_usage_sums(l));
                } else if let Some(t) = total
                    && max_total.as_ref().is_none_or(|m| tt >= m.0)
                {
                    max_total = Some((tt, codex_usage_sums(t)));
                }
            }
        });
        if !had_last && let Some((_, s)) = max_total {
            acc.add(p, *mtime, idx, &s);
        }
        if let Some(fl) = file_limits {
            newest_limits = Some(fl); // files are sorted oldest -> newest
        }
    }
    acc.push("codex", &mut r.tokens);
    match newest_limits {
        Some((rl, observed)) => {
            for (key, weekly) in [("primary", false), ("secondary", true)] {
                let Some(w) = rl.get(key).filter(|w| w.is_object()) else { continue };
                let Some(pct) = w.get("used_percent").and_then(Value::as_f64) else { continue };
                let mins = w.get("window_minutes").and_then(Value::as_u64).map(|m| m as u32);
                let resets = w.get("resets_at").and_then(Value::as_i64);
                if resets.is_some_and(|x| x < p.now) {
                    continue;
                }
                let label = match mins {
                    Some(300) => "5-hour".to_string(),
                    Some(10080) => "Weekly".to_string(),
                    Some(m) if m % 60 == 0 => format!("Every {} h", m / 60),
                    Some(m) => format!("Every {m} min"),
                    None if weekly => "Weekly".to_string(),
                    None => "5-hour".to_string(),
                };
                r.windows.push(LimitWindow {
                    provider: "codex".into(),
                    label,
                    used_percent: pct.clamp(0.0, 100.0),
                    window_minutes: mins,
                    resets_at: resets,
                    observed_at: observed,
                    source: "Codex CLI logs".into(),
                });
            }
        }
        None => r.notes.push("No recent Codex rate-limit data".into()),
    }
}

// ---------- 3. Claude Code ----------

fn claude_code(home: &Path, p: &Periods, r: &mut UsageReport) {
    let dir = home.join(".claude/projects");
    if !dir.is_dir() {
        r.notes.push("Claude Code logs not found".into());
        return;
    }
    let mut files = Vec::new();
    recent_files(&dir, "jsonl", p.now - MAX_AGE_DAYS * DAY, 2, &mut files);
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    let mut acc = Acc::default();
    let mut seen: HashSet<String> = HashSet::new();
    for (idx, (path, mtime)) in files.iter().enumerate() {
        for_each_line(path, |line| {
            if !contains(line, b"\"usage\"") || !contains(line, b"assistant") {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            if v.get("type").and_then(Value::as_str) != Some("assistant") {
                return;
            }
            let Some(msg) = v.get("message") else { return };
            let Some(usage) = msg.get("usage").filter(|u| u.is_object()) else { return };
            if let Some(id) = msg.get("id").and_then(Value::as_str)
                && !seen.insert(id.to_string())
            {
                return;
            }
            let ts = parse_ts(v.get("timestamp")).unwrap_or(*mtime);
            acc.add(
                p,
                ts,
                idx,
                &Sums {
                    input: u(usage, "input_tokens"),
                    output: u(usage, "output_tokens"),
                    cache_read: u(usage, "cache_read_input_tokens"),
                    cache_write: u(usage, "cache_creation_input_tokens"),
                },
            );
        });
    }
    acc.push("claude-code", &mut r.tokens);
}

// ---------- 4. Cursor ----------

fn cursor(home: &Path, p: &Periods, r: &mut UsageReport) {
    let dir = home.join(".cursor/projects");
    let Ok(rd) = fs::read_dir(&dir) else {
        r.notes.push("Cursor projects not found".into());
        return;
    };
    let mut mtimes: Vec<i64> = Vec::new();
    for e in rd.flatten() {
        let tdir = e.path().join("agent-transcripts");
        let Ok(files) = fs::read_dir(&tdir) else { continue };
        for f in files.flatten() {
            if let Some(m) = mtime_secs(&f.path()) {
                mtimes.push(m);
            }
        }
    }
    for (period, since) in [("today", p.today_start), ("7 days", p.week_start)] {
        let hits: Vec<i64> = mtimes.iter().copied().filter(|m| *m >= since).collect();
        r.activity.push(Activity {
            provider: "cursor".into(),
            period: period.into(),
            sessions: hits.len() as u32,
            last_active: mtimes.iter().copied().max(),
        });
    }
}

// ---------- OpenRouter ----------

/// Fetch OpenRouter credit balance.
pub async fn openrouter_credits(api_key: &str) -> anyhow::Result<OpenRouterCredits> {
    let resp = reqwest::Client::new()
        .get("https://openrouter.ai/api/v1/credits")
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?;
    parse_credits(&resp.json::<Value>().await?)
}

fn parse_credits(v: &Value) -> anyhow::Result<OpenRouterCredits> {
    let d = v.get("data").ok_or_else(|| anyhow::anyhow!("missing data"))?;
    let total_credits = d.get("total_credits").and_then(Value::as_f64).ok_or_else(|| anyhow::anyhow!("missing total_credits"))?;
    let total_usage = d.get("total_usage").and_then(Value::as_f64).unwrap_or(0.0);
    Ok(OpenRouterCredits { total_credits, total_usage, remaining: total_credits - total_usage })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);

    fn fake_home() -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-usage-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn rfc(ts: i64) -> String {
        chrono::DateTime::from_timestamp(ts, 0).unwrap().to_rfc3339()
    }

    fn tok<'a>(r: &'a UsageReport, prov: &str, period: &str) -> &'a TokenTotal {
        r.tokens.iter().find(|t| t.provider == prov && t.period == period).unwrap()
    }

    #[test]
    fn empty_home_only_notes() {
        let h = fake_home();
        let r = collect_local(&h);
        assert!(r.windows.is_empty());
        assert!(r.notes.len() >= 4);
        fs::remove_dir_all(h).ok();
    }

    #[test]
    fn claude_limits_v2_v1_and_old() {
        let now = chrono::Utc::now().timestamp();
        let h = fake_home();
        let f = h.join("Library/Application Support/Claude/plan-usage-history.json");
        let body = format!(
            r#"{{"version":2,"samples":[{{"t":{},"org":"x","u":{{"fh":10,"sd":20}}}},{{"t":{},"org":"x","u":{{"fh":150,"sd":42,"so":7,"sn":8}}}}]}}"#,
            (now - 3600) * 1000 - 5000,
            (now - 600) * 1000
        );
        write(f.clone(), &body);
        let r = collect_local(&h);
        let w = |l: &str| r.windows.iter().find(|w| w.label == l).map(|w| w.used_percent);
        assert_eq!(w("5-hour"), Some(100.0));
        assert_eq!(w("Weekly"), Some(42.0));
        assert_eq!(w("Weekly (Opus)"), Some(7.0));
        assert_eq!(w("Weekly (Sonnet)"), Some(8.0));

        // v1 shape, 6 hours old: weekly only
        write(f.clone(), &format!(r#"{{"version":1,"samples":[{{"t":{},"fh":5,"sd":9}}]}}"#, (now - 6 * 3600) * 1000));
        let r = collect_local(&h);
        assert!(r.windows.iter().all(|w| w.label != "5-hour"));
        assert_eq!(r.windows.iter().find(|w| w.label == "Weekly").unwrap().used_percent, 9.0);

        // 8 days old: skipped
        write(f, &format!(r#"{{"version":2,"samples":[{{"t":{},"u":{{"fh":5,"sd":9}}}}]}}"#, (now - 8 * DAY) * 1000));
        let r = collect_local(&h);
        assert!(r.windows.iter().all(|w| w.provider != "claude"));
        fs::remove_dir_all(h).ok();
    }

    #[test]
    fn codex_limits_and_tokens() {
        let now = chrono::Utc::now().timestamp();
        let h = fake_home();
        let ev = |ts: i64, last_in: u64, total: u64, reset1: i64| {
            format!(
                r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{total},"cached_input_tokens":0,"output_tokens":0,"total_tokens":{total}}},"last_token_usage":{{"input_tokens":{last_in},"cached_input_tokens":40,"output_tokens":5,"reasoning_output_tokens":1,"total_tokens":{total}}}}},"rate_limits":{{"primary":{{"used_percent":23.0,"window_minutes":300,"resets_at":{reset1}}},"secondary":{{"used_percent":4.0,"window_minutes":10080,"resets_at":{}}}}}}}}}"#,
                rfc(ts),
                now + DAY
            )
        };
        let mut s = String::new();
        s += &ev(now - 10, 100, 100, now + 3600);
        s.push('\n');
        s += &ev(now - 10, 100, 100, now + 3600); // duplicate event
        s.push('\n');
        s += &ev(now - 5, 200, 300, now + 3600);
        s.push('\n');
        s += &ev(now - 3 * DAY, 1000, 1300, now + 3600);
        s.push('\n');
        s += "not json token_usage\n";
        write(h.join(".codex/sessions/2026/12/16/rollout-a.jsonl"), &s);
        let r = collect_local(&h);
        let today = tok(&r, "codex", "today");
        assert_eq!((today.input, today.cache_read, today.output, today.sessions), (60 + 160, 80, 10, 1));
        let week = tok(&r, "codex", "7 days");
        assert_eq!(week.input, 60 + 160 + 960);
        let five = r.windows.iter().find(|w| w.provider == "codex" && w.label == "5-hour").unwrap();
        assert_eq!(five.used_percent, 23.0);
        assert!(r.windows.iter().any(|w| w.label == "Weekly" && w.provider == "codex"));

        // expired reset is skipped
        let h2 = fake_home();
        write(h2.join(".codex/sessions/2026/12/16/rollout-b.jsonl"), &ev(now - 5, 1, 1, now - 100));
        let r2 = collect_local(&h2);
        assert!(r2.windows.iter().all(|w| w.label != "5-hour"));
        fs::remove_dir_all(h).ok();
        fs::remove_dir_all(h2).ok();
    }

    #[test]
    fn claude_code_dedupe_and_periods() {
        let now = chrono::Utc::now().timestamp();
        let h = fake_home();
        let line = |id: &str, ts: i64, out: u64| {
            format!(
                r#"{{"type":"assistant","timestamp":"{}","message":{{"id":"{id}","usage":{{"input_tokens":10,"output_tokens":{out},"cache_read_input_tokens":3,"cache_creation_input_tokens":2}}}}}}"#,
                rfc(ts)
            )
        };
        let mut a = String::new();
        for l in [line("m1", now - 5, 7), line("m1", now - 5, 7), line("m2", now - 2 * DAY, 4), line("m3", now - 20 * DAY, 100)] {
            a += &l;
            a.push('\n');
        }
        a += "{\"type\":\"user\",\"message\":{\"usage\":{\"input_tokens\":999}}}\n";
        write(h.join(".claude/projects/proj/a.jsonl"), &a);
        write(h.join(".claude/projects/proj/sub/b.jsonl"), &(line("m4", now - 1, 1) + "\n"));
        let r = collect_local(&h);
        let t = tok(&r, "claude-code", "today");
        assert_eq!((t.input, t.output, t.cache_read, t.cache_write, t.sessions), (20, 8, 6, 4, 2));
        let w = tok(&r, "claude-code", "7 days");
        assert_eq!((w.input, w.output, w.sessions), (30, 12, 2));
        fs::remove_dir_all(h).ok();
    }

    #[test]
    fn cursor_activity() {
        let h = fake_home();
        write(h.join(".cursor/projects/slug/agent-transcripts/t1.txt"), "x");
        write(h.join(".cursor/projects/slug2/agent-transcripts/t2.txt"), "x");
        let r = collect_local(&h);
        let a = r.activity.iter().find(|a| a.period == "today").unwrap();
        assert_eq!(a.sessions, 2);
        assert!(a.last_active.is_some());
        fs::remove_dir_all(h).ok();
    }

    #[tokio::test]
    async fn credits_parse() {
        let v: Value = serde_json::from_str(r#"{"data":{"total_credits":10.5,"total_usage":2.0}}"#).unwrap();
        let c = parse_credits(&v).unwrap();
        assert_eq!(c.remaining, 8.5);
        assert!(parse_credits(&serde_json::json!({})).is_err());
    }
}
